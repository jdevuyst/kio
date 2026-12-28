//! Go backend — IR → Go package lowering.
//!
//! Implements the contract in
//! [`specs/backends/go.md`](../../../../specs/backends/go.md): consumes a
//! `Package<Routed>` (post-recovery + post-resolution-lowering — see
//! [`crate::pass::structural_recovery`] and
//! [`crate::pass::route`]) and produces a self-contained Go
//! package as a [`GoPackage`] (file-name → content map).
//!
//! ## The body and the FFI skin
//!
//! Go's **body** computes over erased `any` values: products use `[]any`,
//! opaque host constructors retain their native storage, and private nominal
//! payloads stay inside declaration-owned envelopes. Public erased slots use
//! `Value`, so generic transport preserves that representation even when a
//! concrete native view needs conversion. Runtime type arguments remain erased;
//! exact boundary plans supply the native views and their role adapters.
//!
//! The **skin** is the host's typed contract — the `Host` interface, the
//! semantic facade types, the exported surface, the stable per-signature
//! aliases, and statement-oriented boundary wrappers — and stays fully typed
//! and idiomatic. One backend-neutral prepared boundary transaction is the
//! authority for every public signature and conversion.

#[cfg(feature = "parallel")]
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{Expr, Role, Routed, Type};
use crate::backends::boundary_facade::{
    BoundaryAliasUses, BoundaryFacadeSiteId, BoundaryFacadeSiteOwner, CallableSourceParamAdapter,
    PreparedBoundaryAlias, PreparedBoundaryCallableSites, QualifiedTypeName,
};
use crate::backends::product_rebuild::{
    NominalValueRepresentation, ProductRebuildPlan, bound_product_rebuild_plan,
    whole_product_argument,
};
use crate::backends::skin::{
    FfiDir, HostRoleTable, exact_host_role, host_role_table, runtime_param_name_groups,
};
use crate::host_descriptor;
use crate::pass::resolve::Package;

use super::facade::{
    GoFacadeCatalog, GoFacadeScope, GoFacadeUseRef, GoFacadeUseView, GoForallUse,
    GoLiveCallableEntry, GoLiveExistentialProjectorEntry, GoLiveFacadeUseRef, GoLiveFacadeUseView,
    GoLiveHeadStage, GoLiveNewtypeMemberEntry, GoLiveValueHeadStage, GoLiveValueSourceGroupView,
    GoPublicParameter, GoType,
};
use super::facade_skin::{self, GoFreshNames, GoStatementSink};
use super::naming::GoIdentifier;

/// An unrecoverable error during Go emit. Mirrors
/// [`crate::backends::rust::emit::EmitError`]'s shape — the build
/// dispatcher surfaces these as `BackendError::Build`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitError {
    pub message: String,
}

#[cfg(all(test, feature = "surface"))]
mod facade_consumer_tests {
    use super::*;
    use crate::pass::full::FullPipeline;
    use crate::pass::parser::{parse, parse_package_file, parse_signature_file};
    use crate::pass::resolve::PackageFileEntry;
    use crate::pass::typecheck_full::check_package;
    use crate::pipeline::Pipeline;
    use std::path::{Path, PathBuf};

    const I32_HOST: &str = "I32";
    const TEXT_HOST: &str = "Text";

    #[test]
    fn native_docs_follow_selected_public_declarations() {
        let package = package(
            "mod api;
/// HOST-GENERIC-DOC
host type Box[A];
/// HOST-FN-DOC
host fn effect() -> .;
/// OPAQUE-DOC
pub type { Token: . { pub mk; get; }; };
/// EXPORT-DOC big.Int
pub fn call() -> . { effect() }
/// PRIVATE-DOC
fn hidden() -> . { () }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit documented Go");
        assert!(emitted.host_go.contains("// HOST-FN-DOC\n"));
        assert!(emitted.pkg_go.contains("// EXPORT-DOC big.Int\nfunc "));
        assert!(emitted.shapes_go.contains("// HOST-GENERIC-DOC\ntype "));
        assert!(emitted.shapes_go.contains("// OPAQUE-DOC\ntype "));
        for source in [&emitted.pkg_go, &emitted.host_go, &emitted.shapes_go] {
            assert!(!source.contains("PRIVATE-DOC"));
            assert!(
                !source.contains("\"math/big\""),
                "documentation cannot select imports: {source}"
            );
        }
        assert!(references_big(
            "// big.Int\nfunc f() *big.Int { return nil }"
        ));
        assert!(!references_big("\t// *big.Int\nfunc f() {}"));
        assert!(references_big(r#"var s = "*big.Int"; var p *big.Int"#));
    }

    #[test]
    fn quoted_text_cannot_select_go_imports() {
        let package = package(
            r#"mod api; host type Text role(str);
               pub fn message() -> Text { "Too big. \"*big.Int\" and \\big.Int" }"#,
        );
        let emitted = lower_package(&package, "pkg").expect("emit quoted Go text");
        assert!(emitted.pkg_go.contains("Too big."));
        assert!(!emitted.pkg_go.contains("import \"math/big\""));
    }

    #[test]
    fn native_docs_preserve_executable_bigint_imports() {
        let package = package(
            "mod api; host type Integer role(i128); pub fn identity(value: Integer) -> Integer { value }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit actual bigint binding");
        assert!(emitted.host_go.contains("\"math/big\""));
        assert!(emitted.host_go.contains("*big.Int"));
    }

    #[test]
    fn factory_explains_required_type_choices_without_host_operations() {
        for (program, call) in [
            ("mod api; pub fn ping() { () }", "New(struct{}{})"),
            (
                "mod api; host type Item; pub fn keep(value: Item) -> Item { value }",
                "New[Item](struct{}{})",
            ),
        ] {
            let emitted = lower_package(&package(program), "catalog").unwrap();
            assert!(emitted.pkg_go.contains(call), "{}", emitted.pkg_go);
            assert!(
                emitted.host_go.contains("no methods"),
                "{}",
                emitted.host_go
            );
        }
    }

    #[test]
    fn host_parameter_name_respects_source_owned_package_type() {
        let package = package(
            "mod api; host type Name role(str); pub type _Name = . & . & .;
             host fn ask(value: Name) -> Name;
             host fn row() -> _Name;",
        );
        let emitted = lower_package(&package, "pkg").expect("emit lexical host type");
        assert!(emitted.host_go.contains("type Host[ApiName any]"));
        assert!(emitted.host_go.contains("Ask(value ApiName) ApiName"));
        assert!(emitted.ffi_go.contains("type Name ="));
    }

    #[test]
    fn public_signatures_use_allocated_context_aliases_and_source_labels() {
        let package = package(
            "mod api; host type Text role(str);
             host fn lookup(id: Text) -> Text | .;
             pub fn find_contact(id: Text) -> Text | . { lookup(id) }
             pub fn labels(ns: Text, string: Text, ns_: Text, key: Text) -> Text { ns_ }",
        );
        let emitted = lower_package(&package, "contacts").expect("emit contact signatures");
        assert!(
            emitted
                .host_go
                .contains(&format!("Lookup(id {TEXT_HOST}) LookupResult[{TEXT_HOST}]")),
            "{}",
            emitted.host_go
        );
        assert!(
            emitted.pkg_go.contains(&format!(
                "FindContact(id {TEXT_HOST}) FindContactResult[{TEXT_HOST}]"
            )),
            "{}",
            emitted.pkg_go
        );
        assert!(
            emitted.pkg_go.contains(&format!(
                "Labels(ns__ {TEXT_HOST}, string_ {TEXT_HOST}, ns_ {TEXT_HOST}, key {TEXT_HOST}) {TEXT_HOST}"
            )),
            "{}",
            emitted.pkg_go
        );
    }

    #[test]
    fn generic_exports_use_receiver_methods_and_share_selector_allocation() {
        let package = package(
            "mod api; pub type { Box: .; }; pub fn box() -> . { () } pub fn identity[A](value: A) -> A { value }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit Go receiver methods");
        assert!(
            emitted
                .pkg_go
                .contains("func (ns Api) Identity[A any](value A) A"),
            "{}",
            emitted.pkg_go
        );
        assert!(!emitted.pkg_go.contains("func CallExp_"));
        assert!(emitted.pkg_go.contains(") Box("));
        assert!(emitted.pkg_go.lines().any(|line| {
            line.trim_start().starts_with("Box_") && line.contains("BoxOperations")
        }));
    }

    #[test]
    fn marked_and_unmarked_type_names_keep_distinct_receiver_fields() {
        let package = package("mod api; pub type { Box: .; _Box: .; }");
        let emitted = lower_package(&package, "pkg").expect("emit distinct Go type receivers");
        assert!(emitted.pkg_go.lines().any(|line| {
            line.trim_start().starts_with("Box ") && line.contains("BoxOperations")
        }));
        assert!(emitted.pkg_go.lines().any(|line| {
            line.trim_start().starts_with("Box_") && line.contains("BoxOperations_")
        }));
    }

    #[test]
    fn older_receiver_claim_keeps_its_name_when_a_method_is_added() {
        use crate::backends::public_names::{PublicNameClaim, PublicNameDelta};

        let package = package("mod api; pub type { Box: .; }; pub fn box() -> . { () }");
        let history = [PublicNameDelta {
            generation: 1,
            added: vec![PublicNameClaim {
                id: "type:api:Box".into(),
                scope: "module-scope:api".into(),
                preferred: "Box".into(),
                is_module: false,
                is_source: true,
                forbidden_keys: Default::default(),
            }],
            removed: Vec::new(),
        }];
        let emitted = lower_package_with_history(&package, "pkg", None, &history)
            .expect("emit Go receiver names with checked history");
        assert!(emitted.pkg_go.contains(") Box_("));
        assert!(emitted.pkg_go.lines().any(|line| {
            line.trim_start().starts_with("Box ") && line.contains("BoxOperations")
        }));
    }

    #[test]
    fn boolean_inline_operands_use_native_operators() {
        let package = package(
            "mod api; import __intrinsics__; host type Bool role(bool); pub fn conjunction(left: Bool, right: Bool) -> Bool { __and__[Bool](left, .() { right }) } pub fn disjunction(left: Bool, right: Bool) -> Bool { __or__[Bool](left, .() { right }) }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit native Boolean operations");
        for (name, operator) in [("conjunction", " && "), ("disjunction", " || ")] {
            let method = emitted_method(&emitted.pkg_go, &module_fn_method_name("api", name));
            assert!(method.contains(operator), "{method}");
            assert!(
                !method.contains("func() any"),
                "inline RHS thunk survived: {method}"
            );
        }
    }

    #[test]
    fn callback_origin_stops_at_module_call() {
        let package = package(
            "mod api; host type Flag role(bool);
             fn replace(_input: Flag -> Flag) -> Flag -> Flag { .(value: Flag) { value } }
             pub fn make() -> Flag -> Flag { replace(.(_unused: Flag) { .f[Flag] }) }",
        );
        let crate::ast::Item::FnDef(make) =
            package.module("api").unwrap().module.items.last().unwrap()
        else {
            panic!("expected factory caller");
        };
        let Expr::LowModuleCall { args, .. } = &make.body else {
            panic!("expected a local factory call");
        };
        assert!(underlying_fn_expr_sig(&args[0]).is_some());
        assert!(underlying_fn_expr_sig(&make.body).is_none());
    }

    #[test]
    fn callback_origin_requires_the_final_group_of_an_invoked_literal() {
        use crate::ast::{Meta, Signature, SignatureGroup};
        let meta = Meta::new(crate::span::Span::new(0, 0));
        let result = Expr::FnExpr {
            occurrence: (),
            sig: Signature::from_groups(vec![SignatureGroup::Value(Vec::new())]),
            ret_ty: None,
            body: Box::new(Expr::Unit {
                occurrence: (),
                source_trivia: (),
                meta: meta.clone(),
            }),
            caps: Default::default(),
            meta: meta.clone(),
        };
        let call = |groups| Expr::LowIndirectCall {
            occurrence: (),
            callee: Box::new(Expr::FnExpr {
                occurrence: (),
                sig: Signature::from_groups(vec![SignatureGroup::Value(Vec::new()); groups]),
                ret_ty: None,
                body: Box::new(result.clone()),
                caps: Default::default(),
                meta: meta.clone(),
            }),
            type_args: Vec::new(),
            args: Vec::new(),
            meta: meta.clone(),
            ext: (),
        };
        assert!(underlying_fn_expr_sig(&call(1)).is_some());
        assert!(underlying_fn_expr_sig(&call(2)).is_none());
    }

    fn package(source: &str) -> Package<Routed> {
        let parsed = parse(source).expect("parse Go facade test module");
        let package_file = parse_package_file("pkg pkg; bridge { api; }", None)
            .expect("parse Go facade test package file");
        let (modules, package_file) = FullPipeline::lower_package(
            vec![(PathBuf::from("api.kio"), parsed)],
            Some(package_file),
        )
        .expect("lower Go facade test package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file)
            .expect("build Go facade test package");
        package
            .resolve_imports()
            .expect("resolve Go facade test uses");
        package
            .check_in_body_resolution()
            .expect("resolve Go facade test bodies");
        let prime = check_package(&package).expect("typecheck Go facade test package");
        crate::pass::route::route_package(&crate::pass::structural_recovery::recover_package(
            &prime,
        ))
    }

    #[test]
    #[should_panic(
        expected = "check_literal_annotation established an exact role-typed host annotation"
    )]
    fn routed_invariant_non_host_literal_panics() {
        let package = package("mod api; pub fn unit() -> . { () }");
        let prepared = PreparedBoundaryCallableSites::collect_live(&package).unwrap();
        let facades = GoFacadeCatalog::prepare(&prepared).unwrap();
        let roles = HostRoleTable::new();
        let selective_imports = SelectiveImports::new();
        let qualified_imports = QualifiedImports::new();
        let host_methods = super::super::history::HostMethods::default();
        let mut emitter = BodyEmitter::new(
            &package,
            &roles,
            "api",
            &selective_imports,
            &qualified_imports,
            &facades,
            &host_methods,
        );
        let meta = crate::ast::Meta::new(crate::span::Span::new(0, 0));
        let _ = emitter.emit_into(
            &Expr::IntLit {
                occurrence: (),
                diagnostic: Default::default(),
                digits: "1".into(),
                annotation: Type::Unit { meta: meta.clone() },
                meta,
            },
            GoDestination::Return,
            &mut GoBlock::default(),
        );
    }

    fn replayed_interface(source: &str) -> crate::sig::ReplayedInterface {
        let signature =
            parse_signature_file(source, None).expect("parse retained Go facade test signature");
        crate::sig::replay(&signature).expect("replay retained Go facade test signature")
    }

    fn emitted_method<'a>(source: &'a str, name: &str) -> &'a str {
        let plain = format!(") {name}(");
        let generic = format!(") {name}[");
        let marker_at = [source.find(&plain), source.find(&generic)]
            .into_iter()
            .flatten()
            .min()
            .expect("emitted Go method name");
        let start = source[..marker_at]
            .rfind("func (")
            .expect("emitted Go method start");
        let tail = &source[start..];
        let end = tail[1..]
            .find("\nfunc ")
            .map_or(tail.len(), |offset| offset + 1);
        &tail[..end]
    }

    fn emitted_method_on<'a>(source: &'a str, receiver: &str, name: &str) -> &'a str {
        let start = source
            .find(&format!("func (ns {receiver}"))
            .expect("emitted Go receiver");
        emitted_method(&source[start..], name)
    }

    fn converted_continuation_call(method: &str) -> &str {
        method
            .lines()
            .find(|line| {
                line.contains("__kio_function_call") && line.contains(" = __kio_function_inner")
            })
            .expect("converted host continuation call")
    }

    fn call_arguments(call: &str) -> &str {
        let open = call.find('(').expect("host continuation call open");
        let close = call.rfind(')').expect("host continuation call close");
        &call[open + 1..close]
    }

    fn assert_selected_result_is_returned(method: &str) {
        let selected = method
            .find(" = kioDeferredBodyValue(ns.pkg.host, __kio_existential_selected_callee")
            .expect("selected CPS result call");
        let returned = method
            .rfind("\n\treturn __kio_facade_value")
            .expect("outer facade result return");
        assert!(selected < returned, "{method}");
    }

    fn declares_type(source: &str, name: &str) -> bool {
        source.lines().any(|line| {
            line.strip_prefix("type ")
                .and_then(|declaration| declaration.split([' ', '[']).next())
                == Some(name)
        })
    }

    fn assert_deprecated_declaration(source: &str, declaration: &str) {
        let declaration_at = source
            .find(declaration)
            .unwrap_or_else(|| panic!("missing Go declaration `{declaration}`\n{source}"));
        let declaration_line = source[..declaration_at]
            .rfind('\n')
            .map_or(0, |newline| newline + 1);
        let prefix = &source[..declaration_line];
        let previous = prefix
            .lines()
            .next_back()
            .unwrap_or_else(|| panic!("Go declaration `{declaration}` has no doc comment"));
        assert!(
            previous.trim_start().starts_with("// Deprecated:"),
            "Go declaration `{declaration}` is not immediately deprecated:\n{source}"
        );
    }

    fn sole_host_parameter(source: &str) -> &str {
        source
            .lines()
            .find_map(|line| {
                line.strip_prefix("type Host[")
                    .and_then(|params| params.strip_suffix(" any] interface {"))
            })
            .expect("fixture emits one native host type parameter")
    }

    #[test]
    fn native_parameters_preserve_source_groups_and_function_value_domains() {
        let package = package(
            "mod api; host type I32 role(i32); host fn split(left: I32, right: I32) -> I32; host fn packed(pair: I32 & I32) -> I32; host fn mixed(left: I32, pair: I32 & I32) -> I32; host fn callback(step: (I32 & I32) -> I32) -> I32; pub fn first(left: I32, _right: I32) -> I32 { left } pub fn second((left: I32, _right: I32)) -> I32 { left } pub fn staged(left: I32)(_right: I32) -> I32 { left } pub fn returned(left: I32) -> I32 -> I32 { .(_right) { left } }",
        );
        let emitted = lower_package(&package, "product").expect("emit grouped Go boundaries");
        let atom = sole_host_parameter(&emitted.host_go);
        let pair = format!("Product[{atom}, {atom}]");
        for signature in [
            format!("Split(left {atom}, right {atom}) {atom}"),
            format!("Packed(pair {pair}) {atom}"),
            format!("Mixed(left {atom}, pair {pair}) {atom}"),
            format!("Callback(step CallbackStep[{atom}]) {atom}"),
        ] {
            assert!(
                emitted.host_go.contains(&signature),
                "{signature}\n{}",
                emitted.host_go
            );
        }
        for signature in [
            format!("First(left {atom}, arg1 {atom}) {atom}"),
            format!("Second(arg0 {pair}) {atom}"),
            format!("Staged(left {atom}, arg1 {atom}) {atom}"),
            format!("Returned(left {atom}) ReturnedResult[{atom}]"),
        ] {
            assert!(
                emitted.pkg_go.contains(&signature),
                "{signature}\n{}",
                emitted.pkg_go
            );
        }
        assert!(emitted.pkg_go.contains("package product"));
        assert!(emitted.pkg_go.contains("type Package["));
        assert!(emitted.host_go.contains("type Host["));
        assert!(emitted.pkg_go.contains("func New["));
        assert!(!emitted.pkg_go.contains("CreateProduct"));
        assert!(emitted.shapes_go.contains("type Product["));
        assert!(
            emitted.ffi_go.contains(&format!(
                "type CallbackStep[{atom} any] = func({pair}) {atom}"
            )),
            "{}",
            emitted.ffi_go
        );
        assert!(
            emitted.ffi_go.contains(&format!(
                "type ReturnedResult[{atom} any] = func({atom}) {atom}"
            )),
            "{}",
            emitted.ffi_go
        );
        assert!(!declares_type(&emitted.ffi_go, "MixedPair"));
        assert!(!emitted.ffi_go.contains("type CallbackStepCallbackArg0"));
    }

    #[test]
    fn host_unit_return_has_no_clause_and_unit_parameter_is_publicly_nullary() {
        let package = package(
            "mod api; host type Text role(str); host fn sink(value: Text) -> .; host fn unit_arg(value: .) -> Text;",
        );
        let emitted = lower_package(&package, "pkg").expect("emit Go facade package");
        assert!(
            emitted
                .host_go
                .contains(&format!("Sink(value {TEXT_HOST})\n")),
            "{}",
            emitted.host_go
        );
        assert!(
            !emitted
                .host_go
                .contains(&format!("Sink(value {TEXT_HOST}) Unit")),
            "{}",
            emitted.host_go
        );
        assert!(
            emitted.host_go.contains(&format!("UnitArg() {TEXT_HOST}")),
            "{}",
            emitted.host_go
        );
        assert!(
            !emitted.host_go.contains("UnitArg(value Unit)"),
            "{}",
            emitted.host_go
        );
    }

    #[test]
    fn roleless_host_binding_is_exact_across_the_complete_public_root() {
        let package = package(
            "mod api; host type Token; host fn round(value: Token) -> Token; pub fn exported(value: Token) -> Token { value }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit exact Go host binding");
        let binding = "Token";

        assert!(
            emitted
                .host_go
                .contains(&format!("type Host[{binding} any] interface {{")),
            "{}",
            emitted.host_go
        );
        assert!(
            emitted
                .host_go
                .contains(&format!("Round(value {binding}) {binding}")),
            "{}",
            emitted.host_go
        );
        assert!(
            emitted
                .pkg_go
                .contains(&format!("type Package[{binding} any] struct {{")),
            "{}",
            emitted.pkg_go
        );
        assert!(
            emitted.pkg_go.contains(&format!(
                "func New[{binding} any](host Host[{binding}]) *Package[{binding}]"
            )),
            "{}",
            emitted.pkg_go
        );
        // Go forbids a generic alias whose entire right-hand side is one of
        // the alias's type parameters. The package-root binding itself is the
        // exact public type for these atomic slots; no erased slot alias may
        // replace it.
        assert!(!declares_type(&emitted.ffi_go, "RoundValue"));
        assert!(!declares_type(&emitted.ffi_go, "ExportedResult"));
        for public in [&emitted.host_go, &emitted.pkg_go, &emitted.ffi_go] {
            assert!(!public.contains("Round(value any) any"), "{public}");
        }
    }

    #[test]
    fn role_binding_uses_exact_host_type_and_declaration_keyed_adapters() {
        let package = package(
            "mod api; host type Count role(i32); host fn round(value: Count) -> Count; pub fn via(value: Count) -> Count { round(value) }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit exact Go role binding");
        let binding = "Count";
        let convert_in = "CountToKio";
        let convert_out = "CountFromKio";

        for required in [
            format!("type Host[{binding} any] interface {{"),
            format!("{convert_in}(value {binding}) int32"),
            format!("{convert_out}(value int32) {binding}"),
            format!("Round(value {binding}) {binding}"),
        ] {
            assert!(
                emitted.host_go.contains(&required),
                "{required}\n{}",
                emitted.host_go
            );
        }
        assert!(
            emitted
                .pkg_go
                .contains(&format!("pkg.host.{convert_in}(__kio_value_argument"))
        );
        assert!(emitted.pkg_go.contains(&format!("pkg.host.{convert_out}(")));
    }

    #[test]
    fn parameterized_host_binding_uses_a_declaration_owned_typed_carrier() {
        let package = package(
            "mod api; host type I32 role(i32); host type Box[A]; host fn round(value: Box[I32]) -> Box[I32];",
        );
        let emitted = lower_package(&package, "pkg").expect("emit Go host carrier");
        let atom = sole_host_parameter(&emitted.host_go);
        let carrier = "Box";

        assert!(
            emitted
                .host_go
                .contains(&format!("Round(value {carrier}[{atom}]) {carrier}[{atom}]")),
            "{}",
            emitted.host_go
        );
        for alias in ["RoundValue", "RoundResult"] {
            assert!(!emitted.ffi_go.contains(&format!("type {alias}[")));
        }
        for required in [
            format!("type {carrier}[T0 any] struct {{"),
            format!("func Unsafe{carrier}FromNative[T0 any](value any) {carrier}[T0]"),
            format!("func (value {carrier}[T0]) UnsafeNative() any"),
        ] {
            assert!(
                emitted.shapes_go.contains(&required),
                "{required}\n{}",
                emitted.shapes_go
            );
        }
        assert!(!emitted.host_go.contains("Round(value any) any"));
        assert!(emitted.shapes_go.contains("[0]func(T0)"));
        assert!(
            emitted
                .ffi_go
                .contains(" BoxView[KioI0 KioIndexKind_S]() View[Box[KioI0],")
        );
    }

    #[test]
    fn stage_selection_uses_lexical_names_and_only_semantic_captures() {
        let package = package(
            "mod api; pub type { Box[A]: A { pub mk; get; }; }; pub type { Poly: [B] B -> Box[B] { pub mk; pub get; }; }; pub type { Keep[A]: [C] C -> (A & C) { pub mk; pub get; }; }; pub fn outer[A](a: A) -> Poly { Poly.mk(.[B](b: B) { Box.mk(b) }) } pub fn sparse[A][B](a: A, b: B) -> Keep[B] { Keep.mk(.[C](c: C) { (b, c) }) }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit selected transparent stages");
        assert!(
            emitted
                .ffi_go
                .contains("func SelectPoly[KioI1 KioIndexKind_S](stage ")
        );
        assert!(
            emitted
                .ffi_go
                .contains("func SelectKeep[KioI2 KioIndexKind_S, KioI1 KioIndexKind_S](stage ")
        );
        assert!(emitted.ffi_go.contains(" OuterResultView() View["));
        assert!(
            emitted
                .ffi_go
                .contains("func kioValueExp_Api__outer_ret_selectedFromBody")
        );
        assert!(
            !emitted
                .ffi_go
                .contains("func kioValueExp_Api__outer_ret_selectedIntoBody")
        );
        for line in emitted
            .ffi_go
            .lines()
            .filter(|line| line.starts_with("func Select"))
        {
            let declaration = line.split("](stage").next().unwrap();
            for index in 0..3 {
                assert!(
                    declaration
                        .matches(&format!("KioI{index} KioIndexKind_"))
                        .count()
                        <= 1,
                    "{line}"
                );
            }
        }
    }

    #[test]
    fn contextual_sum_rows_capture_only_referenced_indices_and_prepare_host_arguments() {
        let package = package(
            "mod api; host type Number role(i32); host type Vault[A]; host fn choose() -> (. | Number); pub fn sparse() -> [A] A -> [B] B -> (. | Number) { .[A](a: A)[B](b: B) { choose() } } pub fn round[A](value: Vault[. | A]) -> Vault[. | A] { value }",
        );
        let emitted =
            lower_package(&package, "pkg").expect("emit exact contextual sum dependencies");
        for declaration in emitted
            .shapes_go
            .lines()
            .filter(|line| line.starts_with("type kioSumUse_"))
        {
            if declaration.contains("sparse") {
                assert!(!declaration.contains("KioI0"), "{declaration}");
            }
        }
        assert!(emitted.ffi_go.contains("type RoundValueTypeArg0["));
        assert!(emitted.shapes_go.contains("type Vault[T0 any] struct"));
    }

    #[test]
    fn native_value_aliases_project_package_host_bindings() {
        let package = package(
            "mod api; host type Clock; host type Number role(i32); host type Text role(str);
             pub type Pair[A] = Number & A;
             pub type Outcome = Pair[Text] | Text;
             pub type Constant[A] = Number & Number;
             pub type Wrap = Constant[Clock] | Number;
             host fn accept(value: Outcome) -> Number;
             pub fn classify(value: Outcome) -> Number { accept(value) }
             pub fn anonymous(value: Number | Text) -> Number | Text { value }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit projected Go bindings");

        assert!(
            emitted
                .host_go
                .contains("type Host[Clock any, Number any, Text any]")
        );
        for required in [
            "type Pair[Number any, KioT0 any]",
            "type Outcome[Number any, Text any]",
            "type OutcomePair[Number any, Text any]",
            "func NewOutcomePair[Number any, Text any](value Pair[Number, Text]) Outcome[Number, Text]",
            "type Constant[Number any, KioT0 any] = Product[Number, Number]",
            "func NewWrapConstant[Number any](value Product[Number, Number]) Wrap[Number]",
            "type AnonymousValue[Number any, Text any]",
            "func NewAnonymousValueCase1[Number any, Text any](value Number) AnonymousValue[Number, Text]",
        ] {
            assert!(
                emitted.ffi_go.contains(required),
                "{required}\n{}",
                emitted.ffi_go
            );
        }
        assert!(
            emitted
                .host_go
                .contains("Accept(value Outcome[Number, Text]) Number")
        );
        assert!(
            emitted
                .pkg_go
                .contains("Classify(value Outcome[Number, Text]) Number")
        );
    }

    #[test]
    fn returned_foralls_emit_one_selection_pair_per_source_stage() {
        for depth in 1..=3 {
            let names = ["A", "B", "C"];
            let mut result = ".".to_owned();
            let mut body = "()".to_owned();
            for name in names[..depth].iter().rev() {
                result = format!("[{name}] {name} -> {result}");
                body = format!(".[{name}](value: {name}) {{ {body} }}");
            }
            let package = package(&format!("mod api; pub fn stage() -> {result} {{ {body} }}"));
            let emitted = lower_package(&package, "pkg").expect("emit nested source stages");
            assert_eq!(
                emitted.ffi_go.matches("func SelectStageResult").count(),
                depth
            );
            assert_eq!(
                emitted
                    .ffi_go
                    .lines()
                    .filter(
                        |line| line.starts_with("func NewStageResult") && line.contains("Stage(")
                    )
                    .count(),
                depth
            );
        }
    }

    #[test]
    fn boundary_view_helpers_do_not_expand_the_generic_handle_method_set() {
        let package = package(
            "mod api; host type Number role(i32); host type Vault[A]; host fn store[A](value: Vault[A]) -> Vault[A]; pub type { Box[A]: A { pub mk; get; }; }; pub fn round(value: Box[Number]) -> Box[Number] { value } pub fn identity[A](value: A) -> A { value }",
        );
        let prepared = PreparedBoundaryCallableSites::collect(&package, None).unwrap();
        let facades = GoFacadeCatalog::prepare(&prepared).unwrap();
        let aliases = render_ffi_go(
            &package,
            &facades,
            &GoNames::derive("pkg"),
            &BTreeMap::new(),
            &[],
        )
        .unwrap();
        for line in aliases
            .source
            .lines()
            .filter(|line| line.starts_with("func (pkg "))
        {
            let member = line.split_once(") ").unwrap().1;
            for prefix in ["Value", "Native", "Prepare", "Unprepare"] {
                assert!(!member.starts_with(prefix), "{line}");
            }
        }
        assert!(aliases.source.contains(" NumberView() View["));
        assert!(
            aliases
                .source
                .contains(" VaultView[KioI0 KioIndexKind_S]() View[")
        );
        assert!(
            aliases
                .source
                .contains(" View[KioI0 KioIndexKind_S]() View[")
        );
        assert!(!aliases.source.contains(" IdentityValueView"));
        assert!(!aliases.source.contains("func Prepare"));
        assert!(aliases.source.contains("KioI0 KioIndexKind_S"));
    }

    #[test]
    fn generic_public_member_preparation_is_owned_by_host_declarations() {
        let private_package = package(
            "mod api; host type Number role(i32); host type Vault[A]; pub type { Applied[*F][A]: F[A] { pub mk; get; }; };",
        );
        let emitted =
            lower_package(&private_package, "pkg").expect("emit constructor-only host preparation");
        assert!(emitted.ffi_go.contains(" NumberView() View["));
        assert!(
            emitted
                .ffi_go
                .contains(" VaultView[KioI0 KioIndexKind_S]() View[")
        );
        assert!(
            emitted
                .ffi_go
                .contains("View[Vault[KioI0], KioIndexApply_ASS[VaultIndex, KioI0]]")
        );
        assert!(
            emitted
                .shapes_go
                .contains("type NumberIndex[Native any] struct {")
        );
        assert!(emitted.shapes_go.contains("type VaultIndex struct {"));
        let has_projector = |source: &str| {
            source.lines().any(|line| {
                line.starts_with("func (ns AppliedOperations") && line.contains(") Get")
            })
        };
        assert!(!has_projector(&emitted.pkg_go));

        let public_projector = package(
            "mod api; host type Number role(i32); host type Vault[A]; pub type { Applied[*F][A]: F[A] { pub mk; pub get; }; };",
        );
        let public_emitted =
            lower_package(&public_projector, "pkg").expect("emit public projector control");
        assert!(has_projector(&public_emitted.pkg_go));
    }

    #[test]
    fn exact_host_binding_is_open_world_under_an_unrelated_declaration() {
        let before = lower_package(
            &package("mod api; host type Count role(i32); host fn round(value: Count) -> Count;"),
            "pkg",
        )
        .expect("emit Go host binding before the unrelated declaration");
        let after = lower_package(
            &package(
                "mod api; host type Count role(i32); host fn round(value: Count) -> Count; fn unrelated(value: .) -> . { value }",
            ),
            "pkg",
        )
        .expect("emit Go host binding after the unrelated declaration");

        assert_eq!(before.host_go, after.host_go);
    }

    #[test]
    fn facade_declarations_form_a_complete_go_source_file() {
        let package = package(
            "mod api; host type I32 role(i32); host fn round(value: I32 | I32) -> I32 | I32;",
        );
        let emitted = lower_package(&package, "pkg").expect("emit Go facade package");
        assert!(
            emitted
                .shapes_go
                .starts_with("// Generated by Kio — do not edit by hand.\n\npackage pkg\n\n"),
            "{}",
            emitted.shapes_go
        );
        assert!(emitted.shapes_go.contains("type Sum"));
    }

    #[test]
    fn interleaved_heads_flatten_value_slots_and_keep_exact_host_bindings() {
        let package = package(
            "mod api; host type Text role(str); host fn ordered(value: Text)[T](later: T) -> Text;",
        );
        let emitted = lower_package(&package, "pkg").expect("emit Go facade package");
        assert!(
            emitted.host_go.contains(&format!(
                "Ordered(value {TEXT_HOST}, later Value) {TEXT_HOST}"
            )),
            "{}",
            emitted.host_go
        );
        assert!(!declares_type(&emitted.ffi_go, "OrderedLater"));
        assert!(!declares_type(&emitted.ffi_go, "OrderedValue"));
        assert!(!declares_type(&emitted.ffi_go, "OrderedResult"));
    }

    #[test]
    fn forall_aliases_retain_stages_and_function_legs_are_recursive() {
        let package = package(
            "mod api; host type Text role(str); host fn use_callback(callback: [T] T -> T) -> Text;",
        );
        let emitted = lower_package(&package, "pkg").expect("emit Go facade package");
        assert!(
            emitted.ffi_go.contains(&format!(
                "type UseCallbackInput[{TEXT_HOST} any] = TypeStage["
            )),
            "{}",
            emitted.ffi_go
        );
        assert!(!emitted.ffi_go.contains("type UseCallbackInputResult"));
        assert!(
            emitted
                .ffi_go
                .contains("func SelectUseCallbackCallback[KioI0 KioIndexKind_S,")
        );
        assert!(
            emitted
                .ffi_go
                .contains("func(Prepared[KioI0]) Prepared[KioI0]")
        );
    }

    #[test]
    fn value_view_helpers_share_nested_conversion_code_without_sharing_execution() {
        for depth in [4, 8] {
            let ty = format!("{}.", ". -> ".repeat(depth));
            let package = package(&format!(
                "mod api; pub fn round(value: {ty}) -> {ty} {{ value }}"
            ));
            let emitted = lower_package(&package, "pkg").expect("emit nested Value views");
            // Two public roots, each with one In and Out closure per stage.
            // Re-inlining every suffix would multiply this by the depth.
            assert_eq!(emitted.ffi_go.matches("return func()").count(), 4 * depth);
            assert!(
                emitted
                    .ffi_go
                    .contains("kioValueExp_Api__round_arg0_cbretIntoBody(host,")
            );
            assert!(
                emitted
                    .ffi_go
                    .contains("kioValueExp_Api__round_arg0_cbretFromBody(host,")
            );
        }
    }

    #[test]
    fn opaque_newtype_keeps_a_handle_without_callable_members() {
        let package = package("mod api; pub type { Token: . { mk; get; }; };");
        let emitted = lower_package(&package, "pkg").expect("emit Go facade package");
        assert!(
            emitted.pkg_go.contains("type TokenOperations struct"),
            "{}",
            emitted.pkg_go
        );
        assert!(
            !emitted.pkg_go.contains("func (ns TokenOperations)"),
            "{}",
            emitted.pkg_go
        );
    }

    #[test]
    fn transparent_both_aliases_recurse_into_sum_and_function_payloads() {
        let package = package(
            "mod api; host type I32 role(i32); pub type { Wrapped_sum: I32 | I32 { pub mk; pub get; }; }; pub type { Wrapped_fn: I32 -> I32 { pub mk; pub get; }; }; host fn consume(sum: Wrapped_sum, callback: Wrapped_fn) -> .;",
        );
        let emitted = lower_package(&package, "pkg").expect("emit transparent aliases");

        let host = I32_HOST;
        for fragment in [
            format!("type ConsumeSum[{host} any] = Sum["),
            format!("type ConsumeSumCase1[{host} any] = "),
            format!("type ConsumeSumCase2[{host} any] = "),
            format!("func NewConsumeSumCase1[{host} any](value {host}) ConsumeSum[{host}]"),
            format!("type ConsumeCallback[{host} any] = func({host}) {host}"),
        ] {
            assert!(
                emitted.ffi_go.contains(&fragment),
                "{fragment}\n{}",
                emitted.ffi_go
            );
        }
        assert!(!emitted.ffi_go.contains("type ConsumeSumCase1Value"));
        assert!(!emitted.ffi_go.contains("type ConsumeCallbackCallbackArg0"));
        assert!(
            !emitted
                .ffi_go
                .contains("type ConsumeCallbackCallbackResult")
        );
    }

    #[test]
    fn nested_product_and_sum_alias_paths_keep_every_context_constructible() {
        let package = package(
            "mod api; host type I32 role(i32); host fn nested(value: I32 & (I32 | I32)) -> ((I32 | I32) | I32);",
        );
        let emitted = lower_package(&package, "pkg").expect("emit nested aliases");

        let host = I32_HOST;
        for fragment in [
            format!("type NestedValue[{host} any] = Product[{host}, Sum[{host}, {host}]]"),
            format!("type NestedValueF1[{host} any] = Sum["),
            format!("type NestedValueF1Case1[{host} any] = "),
            format!("type NestedValueF1Case2[{host} any] = "),
            format!("func NewNestedValueF1Case1[{host} any](value {host}) NestedValueF1[{host}]"),
            format!("type NestedResult[{host} any] = Sum["),
            format!("type NestedResultCase1Value[{host} any] = Sum["),
            format!("func NewNestedResultCase1ValueCase1[{host} any]("),
            format!("func NewNestedResultCase1ValueCase2[{host} any]("),
        ] {
            assert!(
                emitted.ffi_go.contains(&fragment),
                "{fragment}\n{}",
                emitted.ffi_go
            );
        }
        assert!(!declares_type(&emitted.ffi_go, "NestedArg1"));
    }

    #[test]
    fn retained_nested_aliases_emit_without_live_methods_or_capabilities() {
        let package = package("mod api;");
        let replayed = replayed_interface(
            r#"sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host fn old(value: . & (. | .)) -> (. | .) | (. & .);
      };
    };
  };
}

v(2) {
  nonbreaking {
    remove {
      api.old;
    };
  };
}
"#,
        );
        let signature = (2, replayed);
        let emitted = lower_package_with_signature(&package, "pkg", Some(&signature))
            .expect("emit retained nested aliases");

        assert!(!emitted.host_go.contains("Old("), "{}", emitted.host_go);
        assert!(!emitted.pkg_go.contains("Old("), "{}", emitted.pkg_go);
        assert!(!emitted.ffi_go.contains("type OldValueF0"));
        for fragment in [
            "type OldValue = Product[",
            "type OldValueF1 = Sum[",
            "func NewOldValueF1Case1(",
            "type OldResultCase1Value = Sum[",
            "type OldResultCase2Value = Product[",
            "func NewOldResultCase1ValueCase2(",
        ] {
            assert!(
                emitted.ffi_go.contains(fragment),
                "{fragment}\n{}",
                emitted.ffi_go
            );
            assert_deprecated_declaration(&emitted.ffi_go, fragment);
        }
        for declaration in [
            "type Product[T0, T1 any] struct {",
            "F0 T0",
            "F1 T1",
            "type SumRow[T0, T1 any] struct {",
            "type Sum[T0, T1 any] = KioSum[",
            "type SumCase1[R, P any] interface {",
            "Value() P",
            "func NewSumCase1[",
            "type ProductIndex[",
            "type SumIndex[",
        ] {
            assert_deprecated_declaration(&emitted.shapes_go, declaration);
        }
        assert_deprecated_declaration(&emitted.ffi_go, "type OldValueIndex = ");
    }

    #[test]
    fn retained_host_type_is_a_deprecated_nominal_not_a_current_host_selection() {
        let package = package("mod api; host type Live; host fn current() -> . & .;");
        let replayed = replayed_interface(
            r#"sig pkg v(3);
v(1) {
  breaking {
    add {
      mod api {
        host type Legacy role(i32);
        host fn old() -> Legacy & .;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.Legacy;
        api.old;

    }
  }
}
"#,
        );
        let signature = (2, replayed);
        let emitted = lower_package_with_signature(&package, "pkg", Some(&signature))
            .expect("emit retained Go host type");
        let live = "Live";
        let retained = "KioHost_M1_C3_apiN6_Legacy";

        assert!(
            emitted
                .host_go
                .contains(&format!("type Host[{live} any] interface {{")),
            "{}",
            emitted.host_go
        );
        assert!(!emitted.host_go.contains(retained), "{}", emitted.host_go);
        assert!(
            !emitted.host_go.contains("LegacyToKio") && !emitted.host_go.contains("LegacyFromKio"),
            "{}",
            emitted.host_go
        );
        assert!(
            emitted.pkg_go.contains(&format!(
                "func New[{live} any](host Host[{live}]) *Package[{live}]"
            )),
            "{}",
            emitted.pkg_go
        );
        assert!(!emitted.pkg_go.contains(retained), "{}", emitted.pkg_go);
        assert_deprecated_declaration(&emitted.shapes_go, &format!("type {retained} struct {{"));

        // The product shell is reached by both `current` and retained `old`.
        // Live provenance wins for that shared declaration, while the
        // site-owned old aliases remain deprecated.
        let product = "type Product[T0, T1 any] struct {";
        assert!(emitted.shapes_go.contains(product), "{}", emitted.shapes_go);
        let product_at = emitted.shapes_go.find(product).unwrap();
        assert!(
            !emitted.shapes_go[..product_at]
                .lines()
                .next_back()
                .is_some_and(|line| line.starts_with("// Deprecated:")),
            "{}",
            emitted.shapes_go
        );
        let index = "type ProductIndex[";
        let index_at = emitted
            .shapes_go
            .find(index)
            .expect("shared live structural index");
        assert!(
            !emitted.shapes_go[..index_at]
                .lines()
                .next_back()
                .is_some_and(|line| line.starts_with("// Deprecated:"))
        );
        assert_deprecated_declaration(&emitted.shapes_go, "type LegacyIndex[Native any] struct {");
        let retained_alias = format!("type OldResult = Product[{retained}, Unit]");
        assert_deprecated_declaration(&emitted.ffi_go, &retained_alias);
    }

    #[test]
    fn retained_newtype_carrier_is_deprecated_without_a_package_capability() {
        let package = package("mod api;");
        let replayed = replayed_interface(
            r#"sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host fn old(value: Token);
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Token: . { pub mk; get } };
      };
    };
  };
}

v(2) {
  breaking {
    remove {
      api.Token;
    };
  };
  nonbreaking {
    remove {
      api.old;
    };
  };
}
"#,
        );
        let signature = (2, replayed);
        let emitted = lower_package_with_signature(&package, "pkg", Some(&signature))
            .expect("emit retained Go newtype carrier");
        let carrier = "Token";

        assert_deprecated_declaration(&emitted.shapes_go, &format!("type {carrier} struct {{"));
        assert_deprecated_declaration(&emitted.ffi_go, "type OldValue = Token");
        assert!(!emitted.host_go.contains("Old("), "{}", emitted.host_go);
        assert!(!emitted.pkg_go.contains("Token"), "{}", emitted.pkg_go);
    }

    #[test]
    fn direct_host_call_preserves_source_groups_unit_effects_and_left_to_right_order() {
        let package = package(
            "mod api; host type I32 role(i32); host fn unit_effect() -> .; host fn value_effect() -> I32; host fn direct(unit: ., grouped: I32 & I32) -> I32; pub fn call() -> I32 { direct(unit_effect(), (value_effect(), value_effect())) }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit regrouped direct host call");
        let atom = sole_host_parameter(&emitted.host_go);
        assert!(
            emitted.host_go.contains(&format!(
                "Direct(unit Unit, grouped Product[{atom}, {atom}]) {atom}"
            )),
            "{}",
            emitted.host_go
        );

        let host_local = |host_member: &str, occurrence: usize| {
            let binding = format!(" = pkg.host.{host_member}");
            let binding_start = emitted
                .pkg_go
                .match_indices(&binding)
                .nth(occurrence)
                .map(|(offset, _)| offset)
                .unwrap_or_else(|| {
                    panic!("missing `{host_member}` binding occurrence {occurrence}")
                });
            let line = emitted.pkg_go[..binding_start + " = ".len()]
                .rsplit_once('\n')
                .map(|(_, line)| line)
                .expect("host binding has a preceding line");
            line.split_once(" = ")
                .map(|(local, _)| local.trim())
                .unwrap_or_else(|| panic!("malformed host binding: {line}"))
                .to_owned()
        };
        let host_invocation = |host_member: &str, occurrence: usize| {
            let local = host_local(host_member, occurrence);
            let binding = format!(" = pkg.host.{host_member}");
            let binding_start = emitted
                .pkg_go
                .match_indices(&binding)
                .nth(occurrence)
                .map(|(offset, _)| offset + binding.len())
                .unwrap_or_else(|| {
                    panic!("missing `{host_member}` binding occurrence {occurrence}")
                });
            emitted.pkg_go[binding_start..]
                .find(&format!("{local}("))
                .map(|offset| binding_start + offset)
                .unwrap_or_else(|| panic!("missing invocation of `{host_member}` local `{local}`"))
        };
        let direct_read = emitted
            .pkg_go
            .find(" = pkg.host.Direct")
            .expect("direct callee is materialized");
        let direct_invocation = host_invocation("Direct", 0);
        let unit_invocation = host_invocation("UnitEffect", 0);
        let first_value_invocation = host_invocation("ValueEffect", 0);
        let second_value_invocation = host_invocation("ValueEffect", 1);
        let expansion = emitted
            .pkg_go
            .find("kioProductSlots(")
            .expect("one product source expands through its prepared RightNest group");
        assert!(
            direct_read < direct_invocation
                && unit_invocation < first_value_invocation
                && first_value_invocation < second_value_invocation
                && second_value_invocation < expansion
                && expansion < direct_invocation,
            "{}",
            emitted.pkg_go
        );
        assert_eq!(emitted.pkg_go.matches("pkg.host.ValueEffect").count(), 2);
    }

    #[test]
    fn interleaved_host_value_replays_type_heads_and_regroups_its_product_source() {
        let package = package(
            "mod api; host type I32 role(i32); host fn staged[A](first: I32)[B](second: I32 & I32) -> I32; pub fn call(first: I32, second: I32, third: I32) -> I32 { staged[I32]( first)[ I32]( (second, third)) }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit interleaved host value");
        let atom = sole_host_parameter(&emitted.host_go);
        assert!(
            emitted.host_go.contains(&format!(
                "Staged(first {atom}, second Product[{atom}, {atom}]) {atom}"
            )),
            "{}",
            emitted.host_go
        );
        assert_eq!(emitted.pkg_go.matches("pkg.host.Staged").count(), 1);
        assert!(
            emitted.pkg_go.matches(".(func() any)()").count() >= 2,
            "{}",
            emitted.pkg_go
        );
        assert!(
            emitted.pkg_go.contains("kioProductSlots("),
            "{}",
            emitted.pkg_go
        );
    }

    #[test]
    fn exported_interleaved_heads_replay_in_order_from_source_groups() {
        let package = package(
            "mod api; host type I32 role(i32); pub fn staged[A](first: I32)[B](second: I32 & I32) -> I32 { first }",
        );
        let emitted = lower_package(&package, "pkg").expect("emit interleaved export");
        let atom = sole_host_parameter(&emitted.host_go);
        assert!(
            emitted.pkg_go.contains(") Staged[A any, B any](")
                && emitted.pkg_go.contains(&format!(
                    "first {atom}, second Product[{atom}, {atom}]) {atom}"
                )),
            "{}",
            emitted.pkg_go
        );
        let method = emitted_method(&emitted.pkg_go, "Staged");
        assert!(!method.contains("type KioT"), "{method}");
        assert!(method.matches(".(func() any)()").count() >= 2, "{method}");
        assert!(method.contains("[]any{"), "{method}");
    }

    #[test]
    fn generic_newtype_heads_replay_and_church_payload_stays_an_ordinary_projector() {
        let package = package(
            "mod api; pub type { Generic[A]: A { pub mk; pub get; }; }; pub type { Church: [R] ([Hidden] . -> R) -> R { pub mk; pub get; }; };",
        );
        let emitted = lower_package(&package, "pkg").expect("emit generic newtype members");

        let make_generic = emitted_method_on(&emitted.pkg_go, "GenericOperations", "Mk");
        assert!(make_generic.contains(".(func() any)()"), "{make_generic}");

        let read_church = emitted_method(&emitted.pkg_go, "Get");
        let header = read_church.lines().next().expect("Church projector header");
        assert!(
            header.contains("func (ns ChurchOperations) Get("),
            "{header}"
        );
        assert!(header.contains("Get(arg0 "), "{header}");
        assert!(!header.contains(", arg1 "), "{header}");
        assert!(header.contains(") ChurchGetResult"), "{header}");
        assert!(
            emitted.ffi_go.contains("type ChurchGetResult = TypeStage["),
            "{}",
            emitted.ffi_go
        );
        assert!(
            !emitted.ffi_go.contains("ChurchGetArg1"),
            "{}",
            emitted.ffi_go
        );
    }

    #[test]
    fn existential_projectors_share_one_grouped_signature_alias_and_invocation_cut() {
        let package = package(
            "mod api; pub type { Single <Hidden>: Hidden { pub mk; pub get; }; }; pub type { Packed[A] <Hidden> <Secret>: A & Hidden & Secret { pub mk; pub get; }; };",
        );
        let emitted = lower_package(&package, "pkg").expect("emit existential projectors");

        let single = emitted_method_on(&emitted.pkg_go, "SingleOperations", "Get");
        let single_header = single.lines().next().expect("Single projector header");
        assert!(
            single_header.contains("func (ns SingleOperations) Get("),
            "{single_header}"
        );
        assert!(
            single_header.contains("Get(arg0 ")
                && single_header.contains(", arg1 SingleGetArg1) Value"),
            "{single_header}"
        );
        assert_eq!(single.matches("= arg1\n").count(), 1, "{single}");
        assert_eq!(
            call_arguments(converted_continuation_call(single))
                .split(", ")
                .count(),
            1,
            "{single}"
        );
        assert!(!single.contains("kioProductSlots("), "{single}");
        assert!(
            single.contains(".(func(any) any)(__kio_member_arg0)"),
            "{single}"
        );
        assert_selected_result_is_returned(single);

        let packed = emitted_method_on(&emitted.pkg_go, "PackedOperations", "Get");
        let packed_header = packed.lines().next().expect("Packed projector header");
        assert!(
            packed_header.contains(") Get[")
                && packed_header.contains(", arg1 PackedGetArg1[KioI0]) Value"),
            "{packed_header}"
        );
        assert_eq!(packed.matches("= arg1\n").count(), 1, "{packed}");
        assert_eq!(packed.matches("kioProductSlots(").count(), 1, "{packed}");
        let expanded = packed.find("kioProductSlots(").expect("Packed expansion");
        let slot0 = packed[expanded..].find("[0]").expect("Packed slot 0") + expanded;
        let slot1 = packed[expanded..].find("[1]").expect("Packed slot 1") + expanded;
        let slot2 = packed[expanded..].find("[2]").expect("Packed slot 2") + expanded;
        let host_call = converted_continuation_call(packed);
        let host_call_at = packed
            .find(host_call)
            .expect("Packed host continuation call");
        assert!(
            expanded < slot0 && slot0 < slot1 && slot1 < slot2 && slot2 < host_call_at,
            "{packed}"
        );
        let host_arguments = call_arguments(host_call);
        assert!(
            host_arguments.starts_with("Product3[Prepared[KioI0], Value, Value]{"),
            "{host_call}"
        );
        assert!(host_arguments.ends_with('}'), "{host_call}");
        assert!(
            packed.contains(".(func(any) any)(__kio_member_arg0)"),
            "{packed}"
        );
        assert_selected_result_is_returned(packed);
        let make_packed = emitted_method_on(&emitted.pkg_go, "PackedOperations", "Mk");
        assert!(
            make_packed.matches(".(func() any)()").count() >= 3,
            "{make_packed}"
        );

        assert!(!emitted.ffi_go.contains("type SingleGetResult"));
        assert!(!emitted.ffi_go.contains("type PackedGetResult"));
        assert!(
            !emitted
                .ffi_go
                .contains("type PackedGetArg1ResultResultCallbackArg0F0")
        );
        for alias in [
            "type SingleGetArg1 = func() func(Value) Value",
            "type PackedGetArg0[KioI0 KioIndexKind_S] = ",
            "type PackedGetArg1[KioI0 KioIndexKind_S] = func() func() func(Product3[Prepared[KioI0], Value, Value]) Value",
            "type PackedGetArg1ResultResultCallbackArg0[KioI0 KioIndexKind_S] = Product3[Prepared[KioI0], Value, Value]",
        ] {
            assert!(
                emitted.ffi_go.contains(alias),
                "{alias}\n{}",
                emitted.ffi_go
            );
        }
    }

    #[test]
    fn nullary_existential_payload_calls_the_continuation_without_a_unit_argument() {
        let package = package(
            "mod api; pub type Erased[A] = .; pub type { Empty <Hidden>: Erased[Hidden] { pub mk; pub get; }; };",
        );
        let emitted = lower_package(&package, "pkg").expect("emit nullary existential projector");
        let projector = emitted_method(&emitted.pkg_go, "Get");
        assert!(
            projector
                .lines()
                .next()
                .unwrap()
                .contains("func (ns EmptyOperations) Get("),
            "{projector}"
        );

        let invoke = projector
            .lines()
            .find(|line| {
                line.trim_start()
                    .starts_with("return kioDeferredBodyValue(")
            })
            .expect("member invokes its continuation");
        assert!(
            invoke.contains("__kio_member_continuation).(func() any)()")
                && invoke.ends_with(".(func() any)()"),
            "{invoke}"
        );
    }
}

impl EmitError {
    pub fn unsupported(message: impl Into<String>) -> Self {
        EmitError {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Emitted Go package — the per-package source files plus the
/// `kio_runtime.go` runtime-support file. Build-side code writes each
/// into the output directory; every emitted file declares the
/// package's namespace as its `package` clause.
///
/// The runtime-support file's content is canonical up to that clause
/// (see [`super::runtime_support_content`]); shipping it on the
/// `GoPackage` keeps the build-side dispatcher's write step uniform —
/// it reads each field and writes one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoPackage {
    /// `pkg.go` — the package's invocable surface: the package-handle
    /// struct, the `New` factory, and every module fn as a
    /// method.
    pub pkg_go: String,
    /// `host.go` — the `Host` interface (one method per
    /// `host fn`).
    pub host_go: String,
    /// `shapes.go` — facade-owned generic product/sum declarations and
    /// concrete nominal carriers reachable from live or retained roots.
    pub shapes_go: String,
    /// `ffi.go` — per-member boundary-type aliases naming the Go type at
    /// every host-fn / export-fn boundary slot, so a host implementation
    /// can reach a shape type by alias rather than re-deriving its
    /// spelling. Mirrors Rust's `src/ffi.rs`.
    pub ffi_go: String,
    /// The runtime-support file content (always the canonical
    /// [`super::runtime_support_content`]).
    pub runtime_go: String,
}

/// Fixed facade roles qualified by the emitted package's namespace.
pub(crate) struct GoNames {
    pub ns: String,
    pub handle: String,
    pub host_ty: String,
    pub factory: String,
}

impl GoNames {
    pub(crate) fn derive(ns: &str) -> GoNames {
        GoNames {
            ns: ns.to_owned(),
            host_ty: "Host".to_owned(),
            factory: "New".to_owned(),
            handle: "Package".to_owned(),
        }
    }

    /// The `*<Handle>` receiver / return type spelling.
    fn handle_ptr(&self, type_arguments: &str) -> String {
        format!("*{}{type_arguments}", self.handle)
    }
}

/// Lower a typed (post-recovery) Kio package to a Go package whose
/// `package` clause is `ns`.
pub fn lower_package(package: &Package<Routed>, ns: &str) -> Result<GoPackage, EmitError> {
    lower_package_with_signature(package, ns, None)
}

/// Lower one package while retaining plan-only facade declarations and stable
/// aliases from an older replayed interface. Removed sites never acquire a
/// live callable capability and therefore cannot emit a host method, export,
/// package handle, or body call.
pub fn lower_package_with_signature(
    package: &Package<Routed>,
    ns: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
) -> Result<GoPackage, EmitError> {
    lower_package_with_history(package, ns, sig, &[])
}

pub(crate) fn lower_package_with_history(
    package: &Package<Routed>,
    ns: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
    history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<GoPackage, EmitError> {
    package.package_file().ok_or_else(|| {
        EmitError::unsupported(
            "Go emitter requires a package file (`<pkg>.pkg.kio`); a package without one has no package boundary to expose",
        )
    })?;

    let names = GoNames::derive(ns);
    let host_desc = host_descriptor::build_host_descriptor(package);
    let roles = host_role_table(&host_desc);

    // Collect the checked boundary once. All public-boundary consumers use
    // the catalog with the final native names.
    let prepared =
        PreparedBoundaryCallableSites::collect(package, sig.map(|(_, replayed)| replayed))
            .unwrap_or_else(|error| {
                unreachable!(
                    "typed Go emission must produce a valid PreparedBoundaryCallableSites \
                     catalog: {error}"
                )
            });
    let function_claims = prepared.sites().filter_map(|site| {
        use crate::backends::boundary_facade::PreparedBoundaryCallableOriginRef;
        let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
            return None;
        };
        match site.origin() {
            PreparedBoundaryCallableOriginRef::Live(_) => Some(super::history::host_claim(
                &site.site().module_segments().join("/"),
                name,
            )),
            PreparedBoundaryCallableOriginRef::Retained(_) => None,
        }
    });
    let role_claims = prepared
        .host_bindings()
        .filter(|binding| {
            use crate::backends::boundary_facade::{
                BoundaryHostBindingOrigin, BoundaryHostTypeBinding,
            };
            binding.origin() == BoundaryHostBindingOrigin::Live
                && matches!(binding.binding(), BoundaryHostTypeBinding::Role(_))
        })
        .flat_map(|binding| {
            super::history::host_role_claims(
                &binding.name().module_segments().join("/"),
                binding.name().name(),
            )
        });
    let host_claims = function_claims
        .chain(role_claims)
        .map(|claim| (claim.id.clone(), claim))
        .collect();
    let host_methods = super::history::HostMethods::allocate(host_claims, history)
        .map_err(EmitError::unsupported)?;
    let fixed_names = || {
        PUBLIC_RUNTIME_NAMES
            .map(|(name, _)| name.to_owned())
            .into_iter()
            .chain([
                names.host_ty.clone(),
                names.handle.clone(),
                names.factory.clone(),
            ])
    };
    let parameter_names = GoFacadeCatalog::root_parameter_names(&prepared, fixed_names().collect());
    let mut facades = GoFacadeCatalog::prepare_with_host_names(
        &prepared,
        &BTreeMap::new(),
        &host_methods,
        parameter_names,
    )
    .unwrap_or_else(go_facade_invariant);
    let source_aliases = facades
        .prepared_sites()
        .public_aliases(package, sig.map(|(_, replayed)| replayed))
        .map_err(|error| EmitError::unsupported(error.to_string()))?;
    let mut aliases = render_ffi_go(package, &facades, &names, &source_aliases, history)?;
    // Alias names and concrete carriers share the package scope. Rebuild
    // the typed catalog only when native allocation changes a carrier or a
    // lexical root type parameter would shadow an emitted package declaration.
    let nominal_allocations = facades.named_nominal_carriers().map(|carrier| {
        let claim = super::history::nominal_carrier_claim(
            &carrier.name().module_segments().join("/"),
            carrier.name().name(),
        );
        (
            &aliases.ordinary_names[&claim.id],
            carrier.public_type().as_str(),
        )
    });
    let host_carrier_allocations = facades.parametric_host_carriers().flat_map(|carrier| {
        let [ty, native] = super::history::host_carrier_claims(
            &carrier.name().module_segments().join("/"),
            carrier.name().name(),
        );
        [
            (
                &aliases.ordinary_names[&ty.id],
                carrier.public_type().as_str(),
            ),
            (
                &aliases.ordinary_names[&native.id],
                carrier.native_constructor().as_str(),
            ),
        ]
    });
    let carrier_allocations = nominal_allocations
        .chain(host_carrier_allocations)
        .collect::<Vec<_>>();
    let parameter_names = GoFacadeCatalog::root_parameter_names(
        &prepared,
        fixed_names()
            .chain(aliases.package_names.iter().cloned())
            .chain(
                facades
                    .claims()
                    .iter()
                    .filter(|(scope, _, _)| matches!(scope, GoFacadeScope::Package))
                    .map(|(_, name, _)| name.as_str().to_owned()),
            )
            .chain(aliases.allocated_package_names.iter().cloned())
            .collect(),
    );
    if aliases
        .ordinary_names
        .keys()
        .any(|id| super::naming::ShapeNames::owns(id))
        || GoFacadeCatalog::index_claims(&prepared).next().is_some()
        || !facades.uses_root_parameter_names(&parameter_names)
        || carrier_allocations
            .into_iter()
            .any(|(allocated, provisional)| allocated.as_str() != provisional)
    {
        facades = GoFacadeCatalog::prepare_with_host_names(
            &prepared,
            &aliases.ordinary_names,
            &host_methods,
            parameter_names,
        )
        .unwrap_or_else(go_facade_invariant);
        aliases = render_ffi_go(package, &facades, &names, &source_aliases, history)?;
    }

    let export_tree = std::mem::take(&mut aliases.export_tree);
    let return_names =
        crate::backends::return_names::ReturnNames::from_allocated(aliases.ordinary_names.clone());
    let host_go = render_host_interface(package, &facades, &names, &host_methods, &aliases)?;
    let method_type_names = fixed_names()
        .chain(aliases.package_names.iter().cloned())
        .chain(aliases.allocated_package_names.iter().cloned())
        .chain(
            facades
                .claims()
                .iter()
                .filter(|(scope, _, _)| matches!(scope, GoFacadeScope::Package))
                .map(|(_, name, _)| name.as_str().to_owned()),
        )
        .chain(
            facades
                .host_bindings()
                .parameters()
                .iter()
                .map(|parameter| parameter.name.to_string()),
        )
        .collect();
    let (pkg_go, body_requirements) = render_facade_pkg_go(
        package,
        &roles,
        &facades,
        &export_tree,
        &names,
        GoExportNames {
            selectors: &return_names,
            aliases: &aliases,
            method_type_names: &method_type_names,
        },
        &host_methods,
    )?;
    facades
        .finish_body_dependencies(body_requirements)
        .unwrap_or_else(go_facade_invariant);
    let source_alias_dependencies =
        render_source_aliases(package, &facades, &source_aliases, &mut aliases)?;
    facades
        .finish_body_dependencies(source_alias_dependencies)
        .unwrap_or_else(go_facade_invariant);
    validate_package_names(
        package,
        &facades,
        &export_tree,
        &aliases,
        &names,
        &return_names,
        &host_methods,
    )?;
    let shape_declarations = facades
        .render_declarations_with_docs(
            |binding| {
                render_doc(
                    crate::backends::boundary_docs::host_type(package, binding),
                    "",
                )
            },
            |entry| render_doc(crate::backends::boundary_docs::newtype(package, entry), ""),
        )
        .unwrap_or_else(go_facade_invariant);
    let shapes_go = format!(
        "// Generated by Kio — do not edit by hand.\n\npackage {}\n\n{shape_declarations}",
        names.ns
    );
    let ffi_go = aliases.source;

    Ok(GoPackage {
        pkg_go: finalize_go_file(pkg_go, ns),
        host_go: finalize_go_file(host_go, ns),
        shapes_go: finalize_go_file(shapes_go, ns),
        ffi_go: finalize_go_file(ffi_go, ns),
        runtime_go: super::runtime_support_content(ns),
    })
}

/// Add imports for the types used in this file and apply gofmt's
/// trailing-whitespace rule (strip
/// trailing blank lines, end with exactly one newline). The emitter
/// aligns struct fields itself and uses tabs throughout, so the only
/// other gofmt drift the emit can introduce is trailing blank lines from
/// per-item `\n\n` spacers at the file tail.
fn finalize_go_file(mut s: String, ns: &str) -> String {
    if references_big(&s) {
        s = inject_import(s, "math/big", ns);
    }
    while s.ends_with('\n') {
        s.pop();
    }
    s.push('\n');
    s
}

// The only qualified type emitted for 128-bit roles is a pointer to
// big.Int. Documentation occupies separate lines and strings cannot
// span lines, so both can be excluded without parsing Go.
fn references_big(s: &str) -> bool {
    s.lines()
        .filter(|line| line.contains("*big.Int") && !line.trim_start().starts_with("//"))
        .any(|line| {
            crate::backends::emitted_text::outside_strings(line)
                .any(|code| code.contains("*big.Int"))
        })
}

fn render_doc(doc: Option<&crate::ast::DocComment>, indent: &str) -> String {
    let mut out = String::new();
    if let Some(doc) = doc {
        let body = crate::backends::doc::render(doc, crate::backends::doc::Dialect::Godoc);
        crate::backends::doc::push_line_comments(&mut out, &body, indent, "//");
    }
    out
}

/// Insert `import "<path>"` immediately after the `package <name>` line.
/// The emitted files have no other imports, so a single-line import is
/// sufficient.
fn inject_import(s: String, path: &str, ns: &str) -> String {
    let marker = format!("package {ns}\n");
    if let Some(pos) = s.find(&marker) {
        let insert_at = pos + marker.len();
        let mut out = String::with_capacity(s.len() + path.len() + 12);
        out.push_str(&s[..insert_at]);
        out.push_str(&format!("\nimport \"{path}\"\n"));
        out.push_str(&s[insert_at..]);
        out
    } else {
        s
    }
}

/// The injective module and leaf component for an exact facade slot path.
/// Paths without source underscores keep the readable `/` -> `_` form.
/// Paths containing underscores use `KioItem_` followed by an encoding in
/// which `_` is `_u` and `/` is `_s`; `__` then separates the module from
/// the word-cased leaf. The internal uppercase letters in `KioItem_` are
/// outside the image of the readable mapping, whose source names are
/// lowercase, and make the fallback Go-exported without losing its reserved
/// identity. The encoded module contains no `__`, so the separator makes the
/// original module/leaf pair recoverable.
fn boundary_alias_member_name(module_path: &str, leaf: &str) -> String {
    qualified_boundary_member_name(module_path, None, leaf)
}

fn host_site_id(module_path: &str, name: &str) -> BoundaryFacadeSiteId {
    BoundaryFacadeSiteId::new(
        module_path.split('/').map(str::to_owned).collect(),
        BoundaryFacadeSiteOwner::HostFunction {
            name: name.to_owned(),
        },
    )
    .unwrap_or_else(|| {
        unreachable!(
            "Routed host declaration `{module_path}.{name}` must have a valid structured facade \
             identity"
        )
    })
}

/// The injective boundary name for an item owned by `module_path` and,
/// optionally, a newtype `qualifier`.
///
/// The readable form flattens a slash-only module path, then keeps the
/// qualifier and leaf as distinct components:
/// `api` + `A` + `b_c` → `Api__A_bC`. If either owner component contains
/// a source underscore, the reserved form encodes the module path and
/// qualifier separately before the word-cased leaf:
/// `api` + `A_b` + `c` → `KioItem_api__AB__c`. The encoded owner
/// components contain no `__`, so every source boundary remains recoverable.
fn qualified_boundary_member_name(
    module_path: &str,
    qualifier: Option<&str>,
    leaf: &str,
) -> String {
    let leaf = crate::backends::public_names::host_name_core(leaf);
    let needs_exact = module_path.contains('_') || qualifier.is_some_and(|q| q.contains('_'));
    if !needs_exact {
        let flat_module = module_path.replace('/', "_");
        return match qualifier {
            Some(q) => format!("{}__{q}_{leaf}", capitalize_first(&flat_module)),
            None => format!("{}__{leaf}", capitalize_first(&flat_module)),
        };
    }

    let mut exact_owner = encode_item_module(module_path);
    if let Some(q) = qualifier {
        exact_owner.push_str("__");
        exact_owner.push_str(&encode_item_module(q));
    }
    format!("KioItem_{exact_owner}__{leaf}")
}

fn encode_item_module(module_path: &str) -> String {
    crate::backends::public_names::encode_host_identity(module_path)
}

/// Capitalize the first character of `s` (ASCII), leaving the rest
/// unchanged. Used to make a mangled boundary name Go-exported.
fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The public aliases and helpers share one Go package namespace. Exact
/// facade slot paths identify contextual claims through signature replay.
struct FfiAliases {
    source: String,
    package_names: Vec<String>,
    allocated_package_names: Vec<String>,
    ordinary_names: BTreeMap<String, String>,
    native_signature_types: BTreeMap<String, (String, String)>,
    signature_types: BTreeMap<String, (String, String)>,
    export_tree: FacadeExportTree,
}

#[derive(Clone)]
enum GoFfiAliasBinder {
    Host(super::facade::GoHostBindingParameter),
    Selected { name: String, constraint: String },
}

impl GoFfiAliasBinder {
    fn name(&self) -> &str {
        match self {
            Self::Host(parameter) => parameter.name.as_str(),
            Self::Selected { name, .. } => name,
        }
    }

    fn constraint(&self) -> &str {
        match self {
            Self::Host(parameter) => parameter.constraint,
            Self::Selected { constraint, .. } => constraint,
        }
    }
}

#[derive(Clone)]
struct GoFfiAliasRootParameters {
    binders: Vec<GoFfiAliasBinder>,
    selected: bool,
}

impl GoFfiAliasRootParameters {
    fn host(facades: &GoFacadeCatalog<'_>) -> Self {
        Self {
            binders: facades
                .host_bindings()
                .parameters()
                .iter()
                .cloned()
                .map(GoFfiAliasBinder::Host)
                .collect(),
            selected: false,
        }
    }

    fn arguments(&self) -> String {
        let arguments = self
            .binders
            .iter()
            .map(|binder| binder.name().to_owned())
            .collect::<Vec<_>>();
        super::facade::append_type_parameters("", &arguments)
    }

    fn declaration(&self) -> String {
        let declarations = self
            .binders
            .iter()
            .map(|binder| format!("{} {}", binder.name(), binder.constraint()))
            .collect::<Vec<_>>();
        super::facade::append_type_parameters("", &declarations)
    }

    // A written child alias may still take an authored argument absent
    // from its representation. Use the canonical type when spelling that
    // argument would reintroduce a binder outside the enclosing scope.
    fn display_type<'a>(
        &self,
        captures: &Self,
        canonical: &'a GoType,
        displayed: &'a GoType,
    ) -> &'a GoType {
        let used = displayed.identifiers().collect::<BTreeSet<_>>();
        let available = captures
            .binders
            .iter()
            .map(GoFfiAliasBinder::name)
            .collect::<BTreeSet<_>>();
        if self
            .binders
            .iter()
            .any(|binder| used.contains(binder.name()) && !available.contains(binder.name()))
        {
            canonical
        } else {
            displayed
        }
    }

    fn push_index(&mut self, name: &str, constraint: &str) {
        self.binders.push(GoFfiAliasBinder::Selected {
            name: name.to_owned(),
            constraint: constraint.to_owned(),
        });
        self.selected = true;
    }

    fn with_index(&self, name: &str, constraint: &str) -> Self {
        let mut parameters = self.clone();
        parameters.push_index(name, constraint);
        parameters
    }

    fn restrict_to(&self, native: &GoType, preserve_indices: bool) -> Self {
        let used = native.identifiers().collect::<BTreeSet<_>>();
        Self {
            binders: self
                .binders
                .iter()
                .filter(|binder| {
                    used.contains(binder.name())
                        || (preserve_indices && matches!(binder, GoFfiAliasBinder::Selected { .. }))
                })
                .cloned()
                .collect(),
            selected: self.selected,
        }
    }

    fn selecting_declaration(&self, name: &str, constraint: &str) -> String {
        let mut selected = self.clone();
        selected.binders.insert(
            0,
            GoFfiAliasBinder::Selected {
                name: name.to_owned(),
                constraint: constraint.to_owned(),
            },
        );
        selected.declaration()
    }
}

fn ffi_site_parameters(
    facades: &GoFacadeCatalog<'_>,
    site: &super::facade::GoFacadeSite<'_>,
) -> GoFfiAliasRootParameters {
    let mut parameters = GoFfiAliasRootParameters::host(facades);
    if !matches!(
        site.id().owner(),
        BoundaryFacadeSiteOwner::HostFunction { .. }
    ) {
        let entry = site.callable_entry().unwrap_or_else(go_facade_invariant);
        for (index, stage) in entry
            .stages()
            .iter()
            .filter_map(|stage| stage.type_stage())
            .enumerate()
        {
            parameters.push_index(&format!("KioI{index}"), &stage.index_constraint());
        }
    }
    parameters
}

fn render_source_aliases(
    package: &Package<Routed>,
    facades: &GoFacadeCatalog<'_>,
    aliases: &BTreeMap<
        crate::backends::boundary_facade::QualifiedTypeName,
        crate::backends::boundary_facade::PreparedBoundaryAlias,
    >,
    output: &mut FfiAliases,
) -> Result<super::facade::GoBodyRequirements, EmitError> {
    use crate::backends::boundary_facade::FacadeUse;

    let applications = GoSourceAliasApplications {
        package,
        facades,
        declarations: aliases,
        retained: None,
    };
    let visible = |name: &QualifiedTypeName| {
        aliases.get(name).is_some_and(|alias| {
            matches!(
                alias.plan.use_at(alias.plan.root()),
                FacadeUse::Product { .. } | FacadeUse::Sum { .. }
            )
        })
    };
    let aliases = aliases
        .iter()
        .filter(|(_, alias)| {
            matches!(
                alias.plan.use_at(alias.plan.root()),
                FacadeUse::Product { .. } | FacadeUse::Sum { .. }
            )
        })
        .collect::<Vec<_>>();
    if aliases.is_empty() {
        return Ok(super::facade::GoBodyRequirements::default());
    }
    let claims = aliases
        .iter()
        .map(|(name, _)| {
            super::history::source_alias_claim(&name.module_segments().join("/"), name.name())
        })
        .collect::<Vec<_>>();
    let allocated = &output.ordinary_names;
    let mut dependencies = super::facade::GoBodyRequirements::default();
    for ((name, alias), claim) in aliases.into_iter().zip(claims) {
        let spelling = &allocated[&claim.id];
        let (site, required, native) = facades
            .host_bindings()
            .alias_site(alias)
            .unwrap_or_else(go_facade_invariant);
        dependencies
            .merge(required)
            .unwrap_or_else(go_facade_invariant);
        let root = site
            .alias_root(alias.binders())
            .unwrap_or_else(go_facade_invariant);
        let all_host = GoFfiAliasRootParameters::host(facades);
        let mut parameters = all_host.restrict_to(&native, true);
        for (index, binder) in alias.binders().enumerate() {
            let (name, constraint) = site.alias_binder(binder, index);
            parameters.push_index(&name, &constraint);
        }
        let display = if alias.removed_at_version.is_none() {
            crate::backends::boundary_facade::project_live_declared_aliases(
                package, name, alias, visible,
            )
        } else {
            Default::default()
        };
        if let GoFacadeUseView::Sum(sum) = root.view().unwrap_or_else(go_facade_invariant) {
            let alias_name = GoIdentifier::new(spelling.clone()).unwrap_or_else(|error| {
                unreachable!("allocated Go alias is a legal identifier: {error}")
            });
            let arm_names = sum
                .arms()
                .iter()
                .map(|arm| -> Result<_, EmitError> {
                    let index = arm.index();
                    let case = super::history::source_alias_case_claim(&claim, index, "", false);
                    let constructor =
                        super::history::source_alias_case_claim(&claim, index, "", true);
                    Ok((
                        index,
                        (
                            allocated[&case.id].clone(),
                            allocated[&constructor.id].clone(),
                            source_arm_type(
                                arm,
                                (&display, &alias.values),
                                Some(allocated),
                                &applications,
                            )?
                            .map(|(name, _)| {
                                let displayed = GoType::new(name);
                                all_host
                                    .display_type(&parameters, arm.payload_type(), &displayed)
                                    .to_string()
                            }),
                        ),
                    ))
                })
                .collect::<Result<BTreeMap<_, _>, _>>()?;
            let exact = sum
                .named_alias(
                    &alias_name,
                    &parameters.declaration(),
                    &parameters.arguments(),
                    alias.removed_at_version,
                    |arm| arm_names[&arm.index()].clone(),
                )
                .unwrap_or_else(go_facade_invariant);
            output.source.push('\n');
            output.source.push_str(exact.declaration());
            output.package_names.extend(
                exact
                    .claims()
                    .iter()
                    .map(|(_, name, _)| name.as_str().to_owned()),
            );
            continue;
        }
        let boundary_type = GoRowSpelling {
            source: (&display, &alias.values),
            names: Some(allocated),
            applications: &applications,
        }
        .value_type(&root)?;
        let boundary_type = all_host.display_type(&parameters, &native, &boundary_type);
        if let Some(version) = alias.removed_at_version {
            output.source.push_str(&format!(
                "\n// Deprecated: retained for signature v{version}.\n"
            ));
        } else {
            output.source.push('\n');
        }
        output.source.push_str(&format!(
            "type {spelling}{} = {boundary_type}\n",
            parameters.declaration()
        ));
        output.package_names.push(spelling.clone());
    }
    Ok(dependencies)
}

pub(super) fn source_alias_case_claims(
    claim: &crate::backends::public_names::PublicNameClaim,
    plan: &crate::backends::boundary_facade::BoundaryFacadePlan,
    values: &crate::backends::value_plan::ValuePlan,
    display: &crate::backends::boundary_facade::BoundaryAliasUses,
) -> Vec<(
    u64,
    (
        crate::backends::public_names::PublicNameClaim,
        crate::backends::public_names::PublicNameClaim,
    ),
)> {
    let crate::backends::boundary_facade::FacadeUse::Sum { shell, args, .. } =
        plan.use_at(plan.root())
    else {
        return Vec::new();
    };
    shell
        .ordered_keys()
        .iter()
        .zip(args)
        .enumerate()
        .map(|(index, (key, use_id))| {
            let index = u64::try_from(index).expect("Go sum case index fits in uint64");
            let source = display
                .uses
                .get(&values.source(*use_id))
                .map(|alias| alias.name.name());
            let suffix = go_sum_case_suffix(key, source);
            (
                index,
                (
                    super::history::source_alias_case_claim(claim, index, &suffix, false),
                    super::history::source_alias_case_claim(claim, index, &suffix, true),
                ),
            )
        })
        .collect()
}

pub(super) fn parameter_suffix(context: &str, label: &str) -> String {
    let name = go_public_component(label);
    if context.ends_with(&name) {
        "Input".to_owned()
    } else {
        name
    }
}

fn go_public_component(source: &str) -> String {
    capitalize_first(&crate::backends::public_names::host_name_core(
        source.trim_start_matches('_'),
    ))
}

struct GoSourceAliasApplications<'a> {
    package: &'a Package<Routed>,
    facades: &'a GoFacadeCatalog<'a>,
    retained: Option<(
        &'a crate::backends::boundary_facade::BoundaryAliasUses,
        &'a BoundaryFacadeSiteId,
        &'a crate::backends::boundary_facade::BoundaryNominalDependencies,
    )>,
    declarations:
        &'a BTreeMap<QualifiedTypeName, crate::backends::boundary_facade::PreparedBoundaryAlias>,
}

pub(super) fn closed_row_children(
    declaration: &PreparedBoundaryAlias,
    display: &BoundaryAliasUses,
) -> BTreeMap<usize, QualifiedTypeName> {
    use crate::backends::boundary_facade::FacadeUse;
    let (FacadeUse::Sum { args, .. } | FacadeUse::Product { args, .. }) =
        declaration.plan.use_at(declaration.plan.root())
    else {
        return BTreeMap::new();
    };
    args.iter()
        .enumerate()
        .filter_map(|(index, id)| {
            let use_ = display.uses.get(&declaration.values.source(*id))?;
            use_.arguments
                .is_empty()
                .then(|| (index, use_.name.clone()))
        })
        .collect()
}

pub(super) trait GoRowApplications {
    fn closed_row_children(
        &self,
        name: &QualifiedTypeName,
    ) -> Result<BTreeMap<usize, QualifiedTypeName>, EmitError>;

    fn render(
        &self,
        use_: &crate::backends::boundary_facade::BoundaryAliasUse,
        occurrence: &GoFacadeUseRef<'_, '_>,
        expected: &GoType,
    ) -> Result<Option<Vec<String>>, EmitError>;
}

impl GoRowApplications for GoSourceAliasApplications<'_> {
    fn closed_row_children(
        &self,
        name: &QualifiedTypeName,
    ) -> Result<BTreeMap<usize, QualifiedTypeName>, EmitError> {
        let declaration = &self.declarations[name];
        if declaration.removed_at_version.is_some() {
            return Ok(BTreeMap::new());
        }
        let display = crate::backends::boundary_facade::project_live_declared_aliases(
            self.package,
            name,
            declaration,
            |child| {
                self.declarations.get(child).is_some_and(|alias| {
                    matches!(
                        alias.plan.use_at(alias.plan.root()),
                        crate::backends::boundary_facade::FacadeUse::Product { .. }
                            | crate::backends::boundary_facade::FacadeUse::Sum { .. }
                    )
                })
            },
        );
        Ok(closed_row_children(declaration, &display))
    }

    fn render(
        &self,
        use_: &crate::backends::boundary_facade::BoundaryAliasUse,
        occurrence: &GoFacadeUseRef<'_, '_>,
        expected: &GoType,
    ) -> Result<Option<Vec<String>>, EmitError> {
        let Some(declaration) = self.declarations.get(&use_.name) else {
            return Ok(None);
        };
        if declaration.removed_at_version.is_none()
            && let Some((display, site, _)) = self.retained
            && !crate::backends::boundary_facade::retained_alias_matches(
                display,
                site,
                &use_.name,
                declaration,
            )
            .map_err(|error| EmitError::unsupported(error.to_string()))?
        {
            return Ok(None);
        }
        if use_.arguments.len() != declaration.binders().len() {
            return Ok(None);
        }
        let ambient = use_
            .scope
            .iter()
            .map(|(param, _)| param.clone())
            .collect::<Vec<_>>();
        let mut arguments = Vec::with_capacity(use_.arguments.len());
        for argument in &use_.arguments {
            let prepared = if let Some((display, site, admitted)) = self.retained {
                let Some(frozen) =
                    crate::backends::boundary_facade::prepare_retained_alias_argument(
                        display, site, &ambient, argument, admitted,
                    )
                    .map_err(|error| EmitError::unsupported(error.to_string()))?
                else {
                    return Ok(None);
                };
                frozen
            } else {
                crate::backends::boundary_facade::prepare_canonical_alias_argument(
                    self.package,
                    &ambient,
                    argument,
                    self.facades.prepared_sites(),
                    |_| false,
                )
                .map_err(|error| EmitError::unsupported(error.to_string()))?
            };
            arguments.push(prepared);
        }
        let application = self
            .facades
            .host_bindings()
            .source_alias_arguments(declaration, use_, &arguments, occurrence)
            .unwrap_or_else(go_facade_invariant);
        Ok(application.and_then(|(arguments, native)| (&native == expected).then_some(arguments)))
    }
}

struct GoRowSpelling<'a> {
    source: (
        &'a BoundaryAliasUses,
        &'a crate::backends::value_plan::ValuePlan,
    ),
    names: Option<&'a BTreeMap<String, String>>,
    applications: &'a dyn GoRowApplications,
}

impl GoRowSpelling<'_> {
    /// A written declaration can name this occurrence only when instantiating
    /// it produces the same native Go type, including any selected indices.
    fn written_row(
        &self,
        parameter_root: Option<crate::backends::value_plan::ValueUseId>,
        parameter: &GoPublicParameter<'_, '_>,
    ) -> Result<Option<(String, QualifiedTypeName)>, EmitError> {
        let (source, values) = self.source;
        let (root, context) = match parameter {
            GoPublicParameter::Value(cursor) => {
                let Some(origin) = cursor.source() else {
                    return Ok(None);
                };
                if !matches!(origin.arena(), super::facade::GoFacadeArenaId::Root) {
                    return Ok(None);
                }
                (values.source(origin.use_id()), cursor)
            }
            GoPublicParameter::Product(product) => {
                let Some(root) = parameter_root else {
                    return Ok(None);
                };
                (root, product.fields()[0].payload())
            }
        };
        let Some(written) = source.uses.get(&root) else {
            return Ok(None);
        };
        let expected = parameter
            .boundary_type()
            .unwrap_or_else(go_facade_invariant);
        let Some(args) = self.applications.render(written, context, &expected)? else {
            return Ok(None);
        };
        let claim = super::history::source_alias_claim(
            &written.name.module_segments().join("/"),
            written.name.name(),
        );
        let name = self
            .names
            .map_or(claim.preferred.as_str(), |names| names[&claim.id].as_str());
        let args = super::facade::append_type_parameters("", &args);
        Ok(Some((format!("{name}{args}"), written.name.clone())))
    }

    fn callback_roots(
        &self,
        function: &super::facade::GoFunctionUse<'_, '_>,
        count: usize,
    ) -> Vec<Option<crate::backends::value_plan::ValueUseId>> {
        use crate::backends::value_plan::ValueUse;
        let source = function.source();
        if !matches!(source.arena(), super::facade::GoFacadeArenaId::Root) {
            return vec![None; count];
        }
        let values = self.source.1;
        let ValueUse::Function { domain, .. } = values.use_at(values.source(source.use_id()))
        else {
            unreachable!("public Go callback has a checked function domain")
        };
        let mut root = *domain;
        (0..count)
            .map(|position| {
                if position + 1 == count {
                    return Some(root);
                }
                let ValueUse::Product { left, right } = values.use_at(root) else {
                    unreachable!("multiple Go callback groups come from a product domain")
                };
                root = *right;
                Some(*left)
            })
            .collect()
    }

    fn parameter_type(
        &self,
        parameter: &GoPublicParameter<'_, '_>,
        root: Option<crate::backends::value_plan::ValueUseId>,
    ) -> Result<GoType, EmitError> {
        if let Some((spelling, _)) = self.written_row(root, parameter)? {
            return Ok(GoType::new(spelling));
        }
        match parameter {
            GoPublicParameter::Value(value) => self.children_type(value),
            GoPublicParameter::Product(product) => self.product_type(product),
        }
    }

    fn product_type(
        &self,
        product: &super::facade::GoProductUse<'_, '_>,
    ) -> Result<GoType, EmitError> {
        let fields = product
            .fields()
            .iter()
            .map(|f| self.value_type(f.payload()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(product
            .with_field_types(&fields)
            .unwrap_or_else(go_facade_invariant))
    }

    fn value_type(&self, value: &GoFacadeUseRef<'_, '_>) -> Result<GoType, EmitError> {
        self.parameter_type(&GoPublicParameter::Value(value.clone()), None)
    }

    fn children_type(&self, value: &GoFacadeUseRef<'_, '_>) -> Result<GoType, EmitError> {
        let native = || value.boundary_type().unwrap_or_else(go_facade_invariant);
        if self.source.0.uses.is_empty()
            || !value
                .source()
                .is_some_and(|s| matches!(s.arena(), super::facade::GoFacadeArenaId::Root))
        {
            return Ok(native());
        }
        match value.view().unwrap_or_else(go_facade_invariant) {
            GoFacadeUseView::Product(product) => self.product_type(&product),
            GoFacadeUseView::HostCarrier {
                carrier,
                arguments,
                boundary_type,
            } => {
                if !carrier_uses_native_arguments(&carrier, &arguments, &boundary_type) {
                    return Ok(boundary_type);
                }
                let shown = arguments
                    .iter()
                    .map(|a| self.value_type(a))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(carrier
                    .applied_type(&shown)
                    .unwrap_or_else(go_facade_invariant))
            }
            GoFacadeUseView::Function(function) => {
                let params = function
                    .public_parameters()
                    .unwrap_or_else(go_facade_invariant);
                let roots = self.callback_roots(&function, params.len());
                let args = params
                    .iter()
                    .zip(roots)
                    .map(|(p, root)| self.parameter_type(p, root).map(|t| t.to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(GoType::new(format!(
                    "func({}) {}",
                    args.join(", "),
                    self.value_type(function.result())?
                )))
            }
            _ => Ok(native()),
        }
    }
}

/// A host carrier over selected Kio indices can differ from the same carrier
/// applied to the ordinary native arguments. Keep the specialized slot name.
fn carrier_uses_native_arguments(
    carrier: &super::facade::GoHostTypeCarrier,
    arguments: &[GoFacadeUseRef<'_, '_>],
    boundary: &GoType,
) -> bool {
    let native = arguments
        .iter()
        .map(|arg| arg.boundary_type().unwrap_or_else(go_facade_invariant))
        .collect::<Vec<_>>();
    carrier
        .applied_type(&native)
        .unwrap_or_else(go_facade_invariant)
        == *boundary
}

fn source_arm_type(
    arm: &super::facade::GoSumArmUse<'_, '_>,
    source: (
        &crate::backends::boundary_facade::BoundaryAliasUses,
        &crate::backends::value_plan::ValuePlan,
    ),
    names: Option<&BTreeMap<String, String>>,
    applications: &dyn GoRowApplications,
) -> Result<Option<(String, bool)>, EmitError> {
    let Some(origin) = arm.payload().source() else {
        return Ok(None);
    };
    if !matches!(origin.arena(), super::facade::GoFacadeArenaId::Root) {
        return Ok(None);
    }
    let Some(use_) = source.0.uses.get(&source.1.source(origin.use_id())) else {
        return Ok(None);
    };
    let closed = use_.arguments.is_empty();
    let Some(arguments) = applications.render(use_, arm.payload(), arm.payload_type())? else {
        return Ok(None);
    };
    let arguments = super::facade::append_type_parameters("", &arguments);
    let claim = super::history::source_alias_claim(
        &use_.name.module_segments().join("/"),
        use_.name.name(),
    );
    let spelling = names.map_or(claim.preferred.as_str(), |names| &names[&claim.id]);
    Ok(Some((format!("{spelling}{arguments}"), closed)))
}

fn go_sum_case_suffix(
    key: &crate::backends::boundary_facade::SemanticKey,
    source_name: Option<&str>,
) -> String {
    use crate::backends::boundary_facade::SemanticKey;
    match key {
        SemanticKey::Bare { name } | SemanticKey::Qualified { name, .. } => {
            go_public_component(name)
        }
        SemanticKey::Positional { index } => source_name
            .map(go_public_component)
            .unwrap_or_else(|| format!("Case{}", index + 1)),
    }
}

#[derive(Default)]
struct GoOrdinaryNames {
    requests: BTreeMap<String, crate::backends::public_names::PublicNameClaim>,
    allocated: Option<BTreeMap<String, String>>,
    views: BTreeMap<String, GoViewRequest>,
    stages: BTreeMap<String, GoStageClaim>,
    stage_contracts: BTreeMap<(String, String), GoStageClaim>,
    shared_alias_paths: BTreeSet<String>,
    native_signature_types: BTreeMap<String, (String, String)>,
    signature_types: BTreeMap<String, (String, String)>,
    public_nominals: Option<BTreeSet<crate::backends::boundary_facade::QualifiedTypeName>>,
    named_nominal_carriers: BTreeSet<QualifiedTypeName>,
    payloads: GoPayloadViews,
}

impl GoOrdinaryNames {
    fn name(&mut self, exact: &str, preferred: &str) -> String {
        if let Some(allocated) = &self.allocated {
            return allocated[exact].clone();
        }
        self.requests.entry(exact.to_owned()).or_insert_with(|| {
            crate::backends::public_names::PublicNameClaim {
                id: exact.to_owned(),
                scope: "go-package".to_owned(),
                preferred: preferred.to_owned(),
                is_module: false,
                is_source: false,
                forbidden_keys: Default::default(),
            }
        });
        exact.to_owned()
    }

    fn view(&mut self, exact: &str, owner: GoViewOwner, preferred: String, id: String) {
        if self.allocated.is_some() {
            return;
        }
        let scope = owner.scope();
        self.views.entry(exact.to_owned()).or_insert(GoViewRequest {
            owner,
            id: id.clone(),
        });
        self.requests
            .entry(id.clone())
            .or_insert(crate::backends::public_names::PublicNameClaim {
                id,
                scope,
                preferred,
                is_module: false,
                is_source: false,
                forbidden_keys: Default::default(),
            });
    }

    fn allocate(
        &mut self,
        history: &[crate::backends::public_names::PublicNameDelta],
        reserved: std::collections::BTreeSet<String>,
    ) -> Result<(), EmitError> {
        self.allocated = Some(
            crate::backends::public_names::allocate_public_names(
                &self.requests.values().cloned().collect::<Vec<_>>(),
                history,
                &BTreeMap::from([("go-package".to_owned(), reserved)]),
                |name| name.trim_end_matches('_').to_owned(),
                str::to_owned,
                |name, ordinal| Some(format!("{name}{}", "_".repeat(ordinal + 1))),
            )
            .map_err(EmitError::unsupported)?,
        );
        Ok(())
    }
}

fn render_callable_aliases(
    package: &Package<Routed>,
    facades: &GoFacadeCatalog<'_>,
    source_aliases: &BTreeMap<
        crate::backends::boundary_facade::QualifiedTypeName,
        crate::backends::boundary_facade::PreparedBoundaryAlias,
    >,
    ordinary: &mut GoOrdinaryNames,
    out: &mut String,
    package_names: &mut Vec<String>,
) -> Result<(), EmitError> {
    let mut visited = BTreeMap::new();
    for site in facades.sites() {
        let root_parameters = ffi_site_parameters(facades, site);
        let visible = |name: &crate::backends::boundary_facade::QualifiedTypeName| {
            source_aliases.get(name).is_some_and(|alias| {
                matches!(
                    alias.plan.use_at(alias.plan.root()),
                    crate::backends::boundary_facade::FacadeUse::Product { .. }
                        | crate::backends::boundary_facade::FacadeUse::Sum { .. }
                )
            })
        };
        let prepared = site.prepared();
        let presentation = if site.removed_at_version().is_some() {
            crate::backends::boundary_facade::project_retained_callable_aliases(
                prepared.plan(),
                prepared.presentation(),
                visible,
            )
        } else {
            crate::backends::boundary_facade::project_live_callable_aliases(
                package, prepared, visible,
            )
        };
        let applications = GoSourceAliasApplications {
            package,
            facades,
            declarations: source_aliases,
            retained: site
                .removed_at_version()
                .map(|_| (&presentation, site.id(), prepared.nominals())),
        };
        render_site_aliases(
            site,
            GoWrittenAliases {
                uses: &presentation,
                values: site.prepared().plan().value_plan(),
                applications: &applications,
            },
            &root_parameters,
            ordinary,
            out,
            package_names,
            &mut visited,
        )?;
    }
    Ok(())
}

struct GoWrittenAliases<'a> {
    uses: &'a crate::backends::boundary_facade::BoundaryAliasUses,
    values: &'a crate::backends::value_plan::ValuePlan,
    applications: &'a dyn GoRowApplications,
}

fn render_site_aliases(
    site: &super::facade::GoFacadeSite<'_>,
    written: GoWrittenAliases<'_>,
    root: &GoFfiAliasRootParameters,
    ordinary: &mut GoOrdinaryNames,
    out: &mut String,
    package_names: &mut Vec<String>,
    visited: &mut BTreeMap<String, String>,
) -> Result<(), EmitError> {
    let source = (written.uses, written.values);
    let prefix = ffi_site_prefix(site.id());
    let context = ffi_context_stem(site.id());
    let mut aliases = GoFfiAliasWriter {
        applications: written.applications,
        out,
        package_names,
        visited,
        ordinary,
        removed_at_version: site.removed_at_version(),
        site: site.id(),
        existential_projector: site.is_existential_projector(),
        retained_presentation: site.retained_presentation(),
    };
    let (parameters, result) = site
        .alias_entry(root.selected, false)
        .unwrap_or_else(go_facade_invariant);
    let payload_stage_owner = |parameter: bool| {
        let leaf = match site.id().owner() {
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. } if parameter => newtype,
            BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. }
                if !parameter && !site.is_existential_projector() =>
            {
                newtype
            }
            _ => return None,
        };
        let nominal = crate::backends::boundary_facade::QualifiedTypeName::new(
            site.id().module_segments().to_vec(),
            leaf,
        )
        .expect("checked Go stage payload owner");
        Some(GoStageOwner {
            nominal,
            stem: go_public_component(leaf),
        })
    };
    let roots = source.0.public_parameter_roots(site.callable());
    for (argument, parameter) in parameters.iter().enumerate() {
        let source_root = roots.get(argument).copied();
        let label = source_root.and_then(|root| source.0.parameter_label(root));
        let slot = label
            .map(|label| parameter_suffix(&context, label))
            .unwrap_or_else(|| format!("Arg{argument}"));
        let mut path = GoFfiAliasPath::new(
            format!("{prefix}_arg{argument}"),
            format!("{context}{slot}"),
            source,
        );
        path.parameter_root = source_root;
        if argument == 0 {
            path.stage_owner = payload_stage_owner(true);
        }
        let tail = label.map(go_public_component).unwrap_or_else(|| {
            if parameters.len() == 1 {
                String::new()
            } else {
                format!("Argument{}", argument + 1)
            }
        });
        aliases.parameter(
            &path.with_helper(format!("{context}{tail}")),
            parameter,
            root,
        )?;
    }
    let mut result_path =
        GoFfiAliasPath::new(format!("{prefix}_ret"), format!("{context}Result"), source)
            .with_helper(format!("{context}Result"));
    result_path.stage_owner = payload_stage_owner(false);
    aliases.value(&result_path, &result, root)?;
    if aliases.ordinary.allocated.is_some()
        && root.selected
        && matches!(
            site.id().owner(),
            BoundaryFacadeSiteOwner::ExportedFunction { .. }
        )
    {
        let (parameters, result) = site
            .alias_entry(true, true)
            .unwrap_or_else(go_facade_invariant);
        for (index, parameter) in parameters.iter().enumerate() {
            let root = roots.get(index).copied();
            let mut path =
                GoFfiAliasPath::new(format!("{prefix}_arg{index}"), String::new(), source);
            path.parameter_root = root;
            aliases.native_signature(&path, parameter)?;
        }
        aliases.native_signature(&result_path, &GoPublicParameter::Value(result))?;
    }
    Ok(())
}

#[cfg(feature = "cli")]
pub(super) fn checked_site_alias_claims(
    id: &BoundaryFacadeSiteId,
    checked: &crate::backends::boundary_facade::CheckedEpochCallablePresentation,
    aliases: &crate::backends::boundary_facade::BoundaryAliasUses,
    payloads: &mut GoPayloadViews,
    rows: &super::history::CheckedGoRowContext<'_>,
    public_nominal: impl Fn(&QualifiedTypeName) -> bool,
) -> Result<BTreeMap<String, crate::backends::public_names::PublicNameClaim>, String> {
    let selected = !matches!(id.owner(), BoundaryFacadeSiteOwner::HostFunction { .. });
    let (site, reachable, bindings) =
        super::facade::GoFacadeSite::prepare_checked_epoch(id, checked, selected)
            .map_err(|error| error.to_string())?;
    let parameters = GoFfiAliasRootParameters {
        binders: Vec::new(),
        selected,
    };
    let mut ordinary = GoOrdinaryNames {
        public_nominals: Some(
            checked
                .nominals
                .declarations()
                .filter(|(name, _)| public_nominal(name))
                .map(|(name, _)| name.clone())
                .collect(),
        ),
        payloads: std::mem::take(payloads),
        ..Default::default()
    };
    let live = !matches!(
        checked.presentation.represented(),
        Some(crate::backends::boundary_facade::RepresentedBoundarySite::Retained { .. })
    );
    for claim in reachable.shape_claims() {
        ordinary.requests.insert(claim.id.clone(), claim);
    }
    for carrier in reachable
        .carriers
        .iter()
        .filter(|carrier| public_nominal(carrier.name()))
    {
        let exact = carrier.name();
        if live {
            ordinary.named_nominal_carriers.insert(exact.clone());
        }
        let claim =
            super::history::nominal_carrier_claim(&exact.module_segments().join("/"), exact.name());
        ordinary.requests.insert(claim.id.clone(), claim);
    }
    render_site_aliases(
        &site,
        GoWrittenAliases {
            uses: aliases,
            values: checked.plan.value_plan(),
            applications: &(&bindings, rows),
        },
        &parameters,
        &mut ordinary,
        &mut String::new(),
        &mut Vec::new(),
        &mut BTreeMap::new(),
    )
    .map_err(|error| error.to_string())?;
    for owner in ordinary
        .views
        .values()
        .map(|request| &request.owner)
        .collect::<BTreeSet<_>>()
    {
        ordinary
            .requests
            .extend(crate::backends::return_names::module_owner_claims(
                &owner.module,
                super::history::RECEIVER_POLICY,
            ));
        for claim in super::history::receiver_type_claims(&owner.module, owner.nominal.as_deref()) {
            ordinary.requests.insert(claim.id.clone(), claim);
        }
    }
    *payloads = ordinary.payloads;
    Ok(ordinary
        .requests
        .into_values()
        .map(|claim| (claim.id.clone(), claim))
        .collect())
}

fn render_ffi_go(
    package: &Package<Routed>,
    facades: &GoFacadeCatalog<'_>,
    names: &GoNames,
    source_aliases: &BTreeMap<
        crate::backends::boundary_facade::QualifiedTypeName,
        crate::backends::boundary_facade::PreparedBoundaryAlias,
    >,
    history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<FfiAliases, EmitError> {
    let mut out = String::new();
    out.push_str("// Generated by Kio — do not edit by hand.\n\n");
    out.push_str(&format!("package {}\n", names.ns));
    let mut package_names = Vec::new();
    let root_parameters = GoFfiAliasRootParameters::host(facades);
    let mut ordinary = GoOrdinaryNames {
        public_nominals: Some(
            facades
                .public_newtypes()
                .map(|ty| ty.name().clone())
                .collect(),
        ),
        ..Default::default()
    };
    ordinary.named_nominal_carriers.extend(
        facades
            .named_nominal_carriers()
            .map(|carrier| carrier.name().clone()),
    );
    let mut provisional = Vec::new();
    render_callable_aliases(
        package,
        facades,
        source_aliases,
        &mut ordinary,
        &mut String::new(),
        &mut provisional,
    )?;
    use super::facade::{GoCarrierNameRole, GoFacadeNameOwner};
    for carrier in facades.named_nominal_carriers() {
        let claim = super::history::nominal_carrier_claim(
            &carrier.name().module_segments().join("/"),
            carrier.name().name(),
        );
        ordinary.requests.insert(claim.id.clone(), claim);
    }
    for (_, claim) in GoFacadeCatalog::index_claims(facades.prepared_sites()) {
        ordinary.requests.insert(claim.id.clone(), claim);
    }
    for claim in facades.shape_claims() {
        ordinary.requests.insert(claim.id.clone(), claim);
    }
    let index_names = facades
        .index_names()
        .values()
        .cloned()
        .chain(facades.shape_indices())
        .collect::<BTreeSet<_>>();
    let reserved = facades
        .claims()
        .iter()
        .filter(|(scope, name, owner)| {
            matches!(scope, GoFacadeScope::Package)
                && !matches!(owner, GoFacadeNameOwner::Shell { shell, .. }
                    if !super::naming::binary_shape(shell))
                && !matches!(
                    owner,
                    GoFacadeNameOwner::SumKey {
                        role: super::facade::GoSumKeyNameRole::PublicCase
                            | super::facade::GoSumKeyNameRole::Constructor,
                        ..
                    }
                )
                && !(matches!(owner, GoFacadeNameOwner::Index { .. })
                    && index_names.contains(name.as_str()))
                && !matches!(owner, GoFacadeNameOwner::Carrier {
                    name, role: GoCarrierNameRole::PublicType,
                } if ordinary.named_nominal_carriers.contains(name))
        })
        .map(|(_, name, _)| name.as_str().to_owned())
        .chain(provisional.into_iter().filter(|name| {
            !ordinary.requests.contains_key(name) && !ordinary.shared_alias_paths.contains(name)
        }))
        .chain(PUBLIC_RUNTIME_NAMES.map(|(name, _)| name.to_owned()))
        .chain(["ErasedIndex".to_owned()])
        .chain([
            names.host_ty.clone(),
            names.handle.clone(),
            names.factory.clone(),
        ])
        .collect();
    let visible = |name: &crate::backends::boundary_facade::QualifiedTypeName| {
        source_aliases.get(name).is_some_and(|alias| {
            matches!(
                alias.plan.use_at(alias.plan.root()),
                crate::backends::boundary_facade::FacadeUse::Product { .. }
                    | crate::backends::boundary_facade::FacadeUse::Sum { .. }
            )
        })
    };
    for (name, alias) in source_aliases {
        if matches!(
            alias.plan.use_at(alias.plan.root()),
            crate::backends::boundary_facade::FacadeUse::Product { .. }
                | crate::backends::boundary_facade::FacadeUse::Sum { .. }
        ) {
            let (_, dependencies, _) = facades
                .host_bindings()
                .alias_site(alias)
                .unwrap_or_else(go_facade_invariant);
            for claim in dependencies.shape_claims() {
                ordinary.requests.insert(claim.id.clone(), claim);
            }
            let claim =
                super::history::source_alias_claim(&name.module_segments().join("/"), name.name());
            let display = if alias.removed_at_version.is_none() {
                crate::backends::boundary_facade::project_live_declared_aliases(
                    package, name, alias, visible,
                )
            } else {
                Default::default()
            };
            for (_, (case, constructor)) in
                source_alias_case_claims(&claim, &alias.plan, &alias.values, &display)
            {
                ordinary.requests.insert(case.id.clone(), case);
                ordinary
                    .requests
                    .insert(constructor.id.clone(), constructor);
            }
            ordinary.requests.insert(claim.id.clone(), claim);
        }
    }
    for carrier in facades.parametric_host_carriers() {
        for claim in super::history::host_carrier_claims(
            &carrier.name().module_segments().join("/"),
            carrier.name().name(),
        ) {
            ordinary.requests.insert(claim.id.clone(), claim);
        }
    }
    for preparation in facades
        .host_preparations()
        .unwrap_or_else(go_facade_invariant)
    {
        let module = preparation.name.module_segments().join("/");
        let leaf = preparation.name.name();
        let claim = super::history::host_view_claim(&module, leaf);
        ordinary.view(
            &preparation.spelling,
            GoViewOwner {
                module: module.clone(),
                nominal: None,
            },
            claim.preferred,
            claim.id,
        );
    }
    let view_owners = ordinary
        .views
        .values()
        .map(|request| request.owner.clone())
        .collect::<BTreeSet<_>>();
    ordinary
        .requests
        .extend(crate::backends::return_names::ReturnNames::current_claims(
            facades.prepared_sites(),
            std::iter::empty(),
            view_owners.iter().map(|owner| owner.module.as_str()),
            super::history::RECEIVER_POLICY,
        ));
    let export_tree = collect_facade_export_namespaces(facades, &view_owners)?;
    export_tree.claim_receiver_types(&mut Vec::new(), &mut ordinary.requests);
    ordinary.allocate(history, reserved)?;
    render_callable_aliases(
        package,
        facades,
        source_aliases,
        &mut ordinary,
        &mut out,
        &mut package_names,
    )?;
    let mut views = GoValueViewRenderer {
        ordinary: &ordinary,
        source: String::new(),
        package_names: Vec::new(),
        visited: BTreeMap::new(),
        emitted_views: BTreeSet::new(),
        emitted_stages: BTreeSet::new(),
        required_converters: Vec::new(),
        converters: BTreeMap::new(),
        host_type: format!("{}{}", names.host_ty, root_parameters.arguments()),
        host_parameters: root_parameters.clone(),
        root_parameters,
    };
    for preparation in facades
        .host_preparations()
        .unwrap_or_else(go_facade_invariant)
    {
        let outer = views.root_parameters.clone();
        for (name, constraint) in &preparation.indices {
            views.root_parameters.push_index(name, constraint);
        }
        views.render(
            &preparation.spelling,
            preparation.boundary_type.to_string(),
            facade_skin::GoValueView::Host(&preparation),
            &[],
        );
        views.root_parameters = outer;
    }
    for live in facades.live_sites() {
        views.root_parameters = ffi_site_parameters(facades, live.site());
        let prefix = ffi_site_prefix(live.site().id());
        match live.site().id().owner() {
            BoundaryFacadeSiteOwner::HostFunction { .. }
            | BoundaryFacadeSiteOwner::ExportedFunction { .. } => {
                let entry = (if views.root_parameters.selected {
                    live.selected_callable_entry()
                } else {
                    live.callable_entry()
                })
                .unwrap_or_else(go_facade_invariant);
                views.visit_entry_arguments(&prefix, &entry)?;
                views.visit_value(&format!("{prefix}_ret"), entry.returned())?;
            }
            BoundaryFacadeSiteOwner::NewtypeConstructor { .. }
            | BoundaryFacadeSiteOwner::NewtypeProjector { .. } => {
                let member = (if views.root_parameters.selected {
                    live.selected_newtype_member_entry()
                } else {
                    live.newtype_member_entry()
                })
                .unwrap_or_else(go_facade_invariant);
                let count = views.visit_entry_arguments(&prefix, member.entry())?;
                if let GoLiveNewtypeMemberEntry::ExistentialProjector(projector) = &member {
                    views.visit_value(&format!("{prefix}_arg{count}"), projector.continuation())?;
                }
                views.visit_value(&format!("{prefix}_ret"), member.result())?;
            }
        }
    }
    views.finish_conversions();
    out.push_str(&views.source);
    package_names.extend(views.package_names);
    let allocated = ordinary
        .allocated
        .expect("ordinary alias claims allocated before emission");
    let allocated_package_names = ordinary
        .requests
        .values()
        .filter(|claim| claim.scope == "go-package")
        .filter_map(|claim| allocated.get(&claim.id).cloned())
        .collect();
    Ok(FfiAliases {
        source: out,
        package_names,
        allocated_package_names,
        export_tree,
        native_signature_types: ordinary.native_signature_types,
        signature_types: ordinary.signature_types,
        ordinary_names: allocated,
    })
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct GoViewOwner {
    module: String,
    nominal: Option<String>,
}

impl GoViewOwner {
    fn scope(&self) -> String {
        match &self.nominal {
            Some(ty) => crate::backends::return_names::member_scope(&self.module, ty),
            None => crate::backends::return_names::module_scope(&self.module),
        }
    }

    fn receiver(&self, roots: &str, allocated: &BTreeMap<String, String>) -> String {
        let claim = super::history::receiver_type_claim(&self.module, self.nominal.as_deref());
        format!("{}{roots}", allocated[&claim.id])
    }
}

#[derive(Default)]
pub(super) struct GoPayloadViews(BTreeMap<GoViewOwner, (GoType, GoType)>);

struct GoViewRequest {
    owner: GoViewOwner,
    id: String,
}

struct GoValueViewRenderer<'a> {
    ordinary: &'a GoOrdinaryNames,
    source: String,
    package_names: Vec<String>,
    visited: BTreeMap<String, String>,
    emitted_views: BTreeSet<String>,
    emitted_stages: BTreeSet<String>,
    required_converters: Vec<String>,
    converters: BTreeMap<String, facade_skin::GoViewConverter>,
    host_type: String,
    host_parameters: GoFfiAliasRootParameters,
    root_parameters: GoFfiAliasRootParameters,
}

impl GoValueViewRenderer<'_> {
    fn render(
        &mut self,
        spelling: &str,
        ty: String,
        view: facade_skin::GoValueView<'_, '_, '_>,
        children: &[facade_skin::GoValueViewChild<'_, '_>],
    ) -> String {
        let captures = view.index_parameters().unwrap_or_else(go_skin_invariant);
        let mut parameters = self.host_parameters.clone();
        for (name, constraint) in &captures {
            parameters.push_index(name, constraint);
        }
        if let Some(previous) = self.visited.insert(spelling.to_owned(), ty.clone()) {
            assert_eq!(previous, ty, "one stable Go Value view has one exact type");
            return parameters.arguments();
        }
        let selector = self.ordinary.views.get(spelling).and_then(|request| {
            if !self.emitted_views.insert(request.id.clone()) {
                return None;
            }
            let allocated = self
                .ordinary
                .allocated
                .as_ref()
                .expect("Go FFI names allocated");
            let name = &allocated[&request.id];
            let receiver = request
                .owner
                .receiver(&self.host_parameters.arguments(), allocated);
            let method_parameters = if captures.is_empty() {
                String::new()
            } else {
                let entries = captures
                    .iter()
                    .map(|(name, constraint)| format!("{name} {constraint}"))
                    .collect::<Vec<_>>();
                format!("[{}]", entries.join(", "))
            };
            Some((name.as_str(), receiver, method_parameters))
        });
        let (source, converters) = facade_skin::render_value_view(
            view,
            children,
            spelling,
            selector.as_ref().map(|(name, receiver, declaration)| {
                (*name, receiver.as_str(), declaration.as_str())
            }),
            &parameters.declaration(),
            &parameters.arguments(),
        )
        .unwrap_or_else(go_skin_invariant);
        self.source.push_str(&source);
        for converter in converters {
            if selector.is_some() {
                self.required_converters.push(converter.name.clone());
            }
            self.converters.insert(converter.name.clone(), converter);
        }
        parameters.arguments()
    }

    fn finish_conversions(&mut self) {
        let mut visited = BTreeSet::new();
        while let Some(name) = self.required_converters.pop() {
            if !visited.insert(name.clone()) {
                continue;
            }
            let converter = self
                .converters
                .remove(&name)
                .unwrap_or_else(|| unreachable!("missing private Go converter {name}"));
            self.required_converters.extend(converter.dependencies);
            self.package_names.push(name);
            self.source.push_str(&converter.source);
        }
    }

    fn visit_entry_arguments(
        &mut self,
        prefix: &str,
        entry: &GoLiveCallableEntry<'_, '_>,
    ) -> Result<usize, EmitError> {
        let mut count = 0;
        for stage in entry.stages() {
            let Some(stage) = stage.value_stage() else {
                continue;
            };
            let parameters = stage
                .public_parameters()
                .unwrap_or_else(go_facade_invariant);
            let mut parameters = parameters.iter();
            for group in stage.source_groups().unwrap_or_else(go_facade_invariant) {
                let fields = match group.view() {
                    GoLiveValueSourceGroupView::UnitValue => continue,
                    GoLiveValueSourceGroupView::Identity(value) => std::slice::from_ref(value),
                    GoLiveValueSourceGroupView::RightNest(fields) => fields,
                };
                let parameter = parameters
                    .next()
                    .expect("each non-unit source group owns one public parameter");
                self.visit_parameter(&format!("{prefix}_arg{count}"), parameter, fields)?;
                count += 1;
            }
            assert!(parameters.next().is_none());
        }
        Ok(count)
    }

    fn visit_parameter<'site, 'source>(
        &mut self,
        spelling: &str,
        parameter: &GoPublicParameter<'site, 'source>,
        fields: &[GoLiveFacadeUseRef<'site, 'source>],
    ) -> Result<Vec<facade_skin::GoValueViewChild<'site, 'source>>, EmitError> {
        match parameter {
            GoPublicParameter::Value(_) => {
                assert_eq!(fields.len(), 1);
                Ok(self
                    .visit_value(spelling, &fields[0])?
                    .into_iter()
                    .collect())
            }
            GoPublicParameter::Product(product) => {
                let mut children = Vec::new();
                for (index, field) in fields.iter().enumerate() {
                    children.extend(self.visit_value(&format!("{spelling}_field{index}"), field)?);
                }
                self.render(
                    spelling,
                    product.boundary_type().to_string(),
                    facade_skin::GoValueView::Product(product, fields),
                    &children,
                );
                Ok(children)
            }
        }
    }

    fn visit_value<'site, 'source>(
        &mut self,
        spelling: &str,
        value: &GoLiveFacadeUseRef<'site, 'source>,
    ) -> Result<Option<facade_skin::GoValueViewChild<'site, 'source>>, EmitError> {
        let mut contextual = value.clone();
        let view = loop {
            match contextual.view().unwrap_or_else(go_facade_invariant) {
                GoLiveFacadeUseView::Transparent { payload } => contextual = payload,
                view => break view,
            }
        };
        match &view {
            GoLiveFacadeUseView::Bottom | GoLiveFacadeUseView::Erased { .. } => return Ok(None),
            _ => {}
        }
        let mut children = Vec::new();
        match view {
            GoLiveFacadeUseView::Product { fields, .. } => {
                for (index, field) in fields.iter().enumerate() {
                    children.extend(self.visit_value(&format!("{spelling}_field{index}"), field)?);
                }
            }
            GoLiveFacadeUseView::Sum { arms, .. } => {
                for (index, arm) in arms.iter().enumerate() {
                    children.extend(self.visit_value(&format!("{spelling}_{index}_value"), arm)?);
                }
            }
            GoLiveFacadeUseView::HostCarrier { arguments, .. } => {
                for (index, argument) in arguments.iter().enumerate() {
                    children
                        .extend(self.visit_value(&format!("{spelling}_typearg{index}"), argument)?);
                }
            }
            GoLiveFacadeUseView::Forall { result, .. } => {
                if let Some((parameter, constraint, selected)) = contextual
                    .select_forall()
                    .unwrap_or_else(go_facade_invariant)
                {
                    let outer = self.root_parameters.clone();
                    let mut captures = self.host_parameters.clone();
                    for (name, kind) in contextual
                        .semantic()
                        .index_parameters()
                        .unwrap_or_else(go_facade_invariant)
                    {
                        captures.push_index(&name, &kind);
                    }
                    self.root_parameters = captures.with_index(parameter.as_str(), &constraint);
                    let selected_child =
                        self.visit_value(&format!("{spelling}_selected"), &selected)?;
                    let selected_arguments = selected_child
                        .as_ref()
                        .map(|child| child.type_arguments.as_str());
                    self.root_parameters = outer;
                    let stage = &self.ordinary.stages[spelling];
                    if self.emitted_stages.insert(stage.maker.clone()) {
                        if let Some(child) = &selected_child {
                            self.required_converters
                                .push(format!("kioValue{}FromBody", child.spelling));
                        }
                        let allocated = self
                            .ordinary
                            .allocated
                            .as_ref()
                            .expect("Go FFI names allocated");
                        let maker_name = &allocated[&stage.maker];
                        let selector_name = &allocated[&stage.selector];
                        self.source.push_str(
                            &facade_skin::render_type_stage_helpers(
                                &contextual,
                                &selected,
                                spelling,
                                maker_name,
                                selector_name,
                                &self.host_type,
                                &captures.declaration(),
                                &captures.selecting_declaration(parameter.as_str(), &constraint),
                                selected_arguments,
                            )
                            .unwrap_or_else(go_skin_invariant),
                        );
                        self.package_names
                            .extend([maker_name.clone(), selector_name.clone()]);
                    }
                } else {
                    children.extend(self.visit_value(&format!("{spelling}_result"), &result)?);
                }
            }
            GoLiveFacadeUseView::Function {
                semantic,
                layout,
                slots,
                result,
            } => {
                let parameters = semantic
                    .public_parameters()
                    .unwrap_or_else(go_facade_invariant);
                let mut parameters = parameters.iter().enumerate();
                for group in layout.public_params() {
                    let (index, parameter) = parameters
                        .next()
                        .expect("each non-unit function group owns one public parameter");
                    children.extend(self.visit_parameter(
                        &format!("{spelling}_cbarg{index}"),
                        parameter,
                        &slots[group.facade_slots()],
                    )?);
                }
                assert!(parameters.next().is_none());
                children.extend(self.visit_value(&format!("{spelling}_cbret"), &result)?);
            }
            _ => {}
        }
        let type_arguments = self.render(
            spelling,
            value
                .boundary_type()
                .unwrap_or_else(go_facade_invariant)
                .to_string(),
            facade_skin::GoValueView::Value(value),
            &children,
        );
        Ok(Some(facade_skin::GoValueViewChild {
            cursor: value.clone(),
            spelling: spelling.to_owned(),
            type_arguments,
        }))
    }
}

fn ffi_site_prefix(site: &BoundaryFacadeSiteId) -> String {
    let module = site.module_segments().join("/");
    match site.owner() {
        BoundaryFacadeSiteOwner::HostFunction { name } => {
            format!("Env_{}", boundary_alias_member_name(&module, name))
        }
        BoundaryFacadeSiteOwner::ExportedFunction { name } => {
            format!("Exp_{}", boundary_alias_member_name(&module, name))
        }
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
        | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => format!(
            "Exp_{}",
            qualified_boundary_member_name(&module, Some(newtype), member)
        ),
    }
}

pub(super) fn ffi_context_stem(site: &BoundaryFacadeSiteId) -> String {
    match site.owner() {
        BoundaryFacadeSiteOwner::HostFunction { name }
        | BoundaryFacadeSiteOwner::ExportedFunction { name } => go_public_component(name),
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
        | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
            format!(
                "{}{}",
                go_public_component(newtype),
                go_public_component(member)
            )
        }
    }
}

#[derive(Clone)]
struct GoFfiAliasPath<'a> {
    parameter_root: Option<crate::backends::value_plan::ValueUseId>,
    named_source_payload: bool,
    declared_owner: Option<QualifiedTypeName>,
    exact: String,
    public: String,
    helper: Option<String>,
    stage_owner: Option<GoStageOwner>,
    shared_alias_owner: Option<crate::backends::boundary_facade::QualifiedTypeName>,
    view_boundary: bool,
    source: (
        &'a crate::backends::boundary_facade::BoundaryAliasUses,
        &'a crate::backends::value_plan::ValuePlan,
    ),
}

impl<'a> GoFfiAliasPath<'a> {
    fn new(
        exact: String,
        public: String,
        source: (
            &'a crate::backends::boundary_facade::BoundaryAliasUses,
            &'a crate::backends::value_plan::ValuePlan,
        ),
    ) -> Self {
        Self {
            exact,
            public,
            helper: None,
            stage_owner: None,
            shared_alias_owner: None,
            parameter_root: None,
            named_source_payload: false,
            declared_owner: None,
            view_boundary: true,
            source,
        }
    }

    fn with_helper(mut self, helper: String) -> Self {
        self.helper = Some(helper);
        self
    }

    fn child(&self, exact: &str, public: &str) -> Self {
        self.helper_child(exact, public, public)
    }

    fn helper_child(&self, exact: &str, public: &str, helper: &str) -> Self {
        Self {
            exact: format!("{}_{exact}", self.exact),
            public: format!("{}{public}", self.public),
            helper: self
                .helper
                .as_ref()
                .map(|parent| format!("{parent}{helper}")),
            stage_owner: self.stage_owner.as_ref().map(|owner| GoStageOwner {
                nominal: owner.nominal.clone(),
                stem: format!("{}{helper}", owner.stem),
            }),
            shared_alias_owner: None,
            parameter_root: None,
            named_source_payload: false,
            declared_owner: None,
            view_boundary: false,
            source: self.source,
        }
    }

    fn inherit_declared_child(
        &mut self,
        owner: Option<&QualifiedTypeName>,
        child: &GoFacadeUseRef<'_, '_>,
    ) {
        if let Some(owner) = owner
            && let Some(origin) = child.source()
            && matches!(origin.arena(), super::facade::GoFacadeArenaId::Root)
            && child
                .closed_source_type(origin.use_id())
                .unwrap_or_else(go_facade_invariant)
                == child.boundary_type().unwrap_or_else(go_facade_invariant)
        {
            self.declared_owner = Some(owner.clone());
            self.named_source_payload = true;
        }
    }

    fn arm_suffix(&self, arm: &super::facade::GoSumArmUse<'_, '_>) -> String {
        let (display, values) = self.source;
        let source = arm
            .payload()
            .source()
            .filter(|source| matches!(source.arena(), super::facade::GoFacadeArenaId::Root))
            .and_then(|source| display.uses.get(&values.source(source.use_id())))
            .map(|alias| alias.name.name());
        go_sum_case_suffix(arm.semantic_key(), source)
    }
}

#[derive(Clone)]
struct GoStageOwner {
    nominal: crate::backends::boundary_facade::QualifiedTypeName,
    stem: String,
}

#[derive(Clone)]
struct GoStageClaim {
    maker: String,
    selector: String,
}

fn alpha_go_type(typed: &str, binders: &BTreeMap<&str, String>) -> String {
    let delimiter = |ch: char| !ch.is_ascii_alphanumeric() && ch != '_';
    let mut parts = String::new();
    for token in typed.split_inclusive(delimiter) {
        let leaf = token.trim_end_matches(delimiter);
        parts.push_str(binders.get(leaf).map_or(leaf, String::as_str));
        parts.push_str(&token[leaf.len()..]);
    }
    parts
}

fn stage_representation(
    cursor: &GoFacadeUseRef<'_, '_>,
    forall: &GoForallUse<'_, '_>,
    parameter: &GoType,
    constraint: &str,
    selected: &GoFacadeUseRef<'_, '_>,
) -> String {
    let captures = cursor
        .index_parameters()
        .unwrap_or_else(go_facade_invariant);
    let binders = captures
        .iter()
        .map(|(binder, _)| binder.as_str())
        .chain([parameter.as_str()])
        .enumerate()
        .map(|(index, binder)| (binder, format!("I{index}")))
        .collect::<BTreeMap<_, _>>();
    // The package-wide host tuple occupies TypeStage's third parameter;
    // Kio function values always render an explicit result, including Unit.
    // Retain exact used host roles in the index while ignoring the common
    // package tuple's unrelated host parameters in the allocation identity.
    let host_context = format!(", {}]", cursor.stage_host_type());
    let normalized = |ty: &GoType| {
        alpha_go_type(
            &ty.as_str().replace(&host_context, ", HostContext]"),
            &binders,
        )
    };
    let exact = cursor
        .index_type()
        .unwrap_or_else(go_facade_invariant)
        .expect("selectable stage has its exact index");
    let body = forall
        .result()
        .boundary_type()
        .unwrap_or_else(go_facade_invariant);
    let selected_type = selected.boundary_type().unwrap_or_else(go_facade_invariant);
    let selected_index = selected.index_type().unwrap_or_else(go_facade_invariant);
    let types = [
        normalized(forall.boundary_type()),
        normalized(&exact),
        normalized(&body),
        normalized(&selected_type),
    ];
    format!(
        "{:?}:{constraint}:{types:?}:{:?}",
        captures.iter().map(|(_, kind)| kind).collect::<Vec<_>>(),
        selected_index.as_ref().map(normalized)
    )
}

fn plain_go_product(product: &super::facade::GoProductUse<'_, '_>) -> bool {
    product.boundary_type().as_str().starts_with("Product[")
        && product.fields().iter().all(|field| {
            match field.payload().view().unwrap_or_else(go_facade_invariant) {
                GoFacadeUseView::Unit
                | GoFacadeUseView::Erased { .. }
                | GoFacadeUseView::Native { .. }
                | GoFacadeUseView::ExactHost { .. } => true,
                GoFacadeUseView::Prepared { boundary_type } => boundary_type
                    .as_str()
                    .strip_prefix("Prepared[KioI")
                    .and_then(|index| index.strip_suffix(']'))
                    .is_some_and(|index| {
                        !index.is_empty() && index.bytes().all(|ch| ch.is_ascii_digit())
                    }),
                _ => false,
            }
        })
}

fn needs_go_product_alias(
    path: &GoFfiAliasPath<'_>,
    product: &super::facade::GoProductUse<'_, '_>,
) -> bool {
    !plain_go_product(product)
        && (path.view_boundary
            || path.shared_alias_owner.is_some()
            || !product.boundary_type().as_str().starts_with("Product["))
}

struct GoFfiAliasWriter<'a> {
    applications: &'a dyn GoRowApplications,
    retained_presentation: bool,
    out: &'a mut String,
    package_names: &'a mut Vec<String>,
    visited: &'a mut BTreeMap<String, String>,
    ordinary: &'a mut GoOrdinaryNames,
    removed_at_version: Option<u32>,
    site: &'a BoundaryFacadeSiteId,
    existential_projector: bool,
}

impl GoFfiAliasWriter<'_> {
    fn stage_owner(
        &self,
        path: &GoFfiAliasPath<'_>,
        cursor: &GoFacadeUseRef<'_, '_>,
    ) -> Option<GoStageOwner> {
        let Some(super::facade::GoFacadeArenaId::TransparentPayload(nominal)) =
            cursor.source().map(|source| source.arena())
        else {
            return path.stage_owner.clone();
        };
        if let Some(owner) = &path.stage_owner
            && owner.nominal == *nominal
        {
            return Some(owner.clone());
        }
        let nominal = nominal.clone();
        let captured = cursor
            .index_parameters()
            .unwrap_or_else(go_facade_invariant)
            .len();
        if cursor
            .nominal_arity(&nominal)
            .is_some_and(|arity| arity > captured)
        {
            return None;
        }
        Some(GoStageOwner {
            stem: go_public_component(nominal.name()),
            nominal,
        })
    }

    fn claim_stage(
        &mut self,
        path: &GoFfiAliasPath<'_>,
        cursor: &GoFacadeUseRef<'_, '_>,
        forall: &GoForallUse<'_, '_>,
        selection: (&GoType, &str, &GoFacadeUseRef<'_, '_>),
        owner: Option<&GoStageOwner>,
    ) {
        if self.removed_at_version.is_some() || self.ordinary.allocated.is_some() {
            return;
        }
        let Some(context) = &path.helper else { return };
        let (identity, stem) = match owner {
            Some(owner) => (
                format!(
                    "nominal:{}.{}:{}",
                    owner.nominal.module_segments().join("/"),
                    owner.nominal.name(),
                    owner.stem
                ),
                &owner.stem,
            ),
            None => (format!("callable:{}", ffi_site_prefix(self.site)), context),
        };
        let (parameter, constraint, selected) = selection;
        let key = stage_representation(cursor, forall, parameter, constraint, selected);
        let contract = (identity, key);
        let stage = if let Some(stage) = self.ordinary.stage_contracts.get(&contract) {
            stage.clone()
        } else {
            let (identity, key) = &contract;
            let maker = format!("go-stage-maker:{identity}:{key}");
            let selector = format!("go-stage-selector:{identity}:{key}");
            self.ordinary.name(&maker, &format!("New{stem}Stage"));
            self.ordinary.name(&selector, &format!("Select{stem}"));
            let stage = GoStageClaim { maker, selector };
            self.ordinary
                .stage_contracts
                .insert(contract, stage.clone());
            stage
        };
        self.ordinary.stages.insert(path.exact.clone(), stage);
    }

    fn claim_compound_view(&mut self, path: &GoFfiAliasPath<'_>, native: &GoType, index: &GoType) {
        if self.ordinary.allocated.is_some()
            || self.removed_at_version.is_some()
            || path.helper.is_none()
            || !path.view_boundary
        {
            return;
        }
        let (newtype, direction) = match self.site.owner() {
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. }
                if path.exact.ends_with("_arg0") =>
            {
                (newtype, "Constructor")
            }
            BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. }
                if path.exact.ends_with("_ret") && !self.existential_projector =>
            {
                (newtype, "Projector")
            }
            _ => return self.claim_view(path, None),
        };
        let module = self.site.module_segments().join("/");
        let owner = GoViewOwner {
            module: module.clone(),
            nominal: Some(newtype.clone()),
        };
        let expected = self
            .ordinary
            .payloads
            .0
            .entry(owner.clone())
            .or_insert_with(|| (native.clone(), index.clone()));
        let (id, preferred) = if &expected.0 == native && &expected.1 == index {
            (
                format!("go-nominal-payload:{module}.{newtype}"),
                "PayloadView".to_owned(),
            )
        } else {
            (
                format!("go-nominal-payload:{module}.{newtype}:{direction}"),
                format!("{direction}PayloadView"),
            )
        };
        self.ordinary.view(&path.exact, owner, preferred, id);
    }

    fn claim_view(
        &mut self,
        path: &GoFfiAliasPath<'_>,
        nominal: Option<&crate::backends::boundary_facade::QualifiedTypeName>,
    ) {
        let Some(stem) = &path.helper else { return };
        if self.removed_at_version.is_some() || self.ordinary.allocated.is_some() {
            return;
        }
        let nominal = nominal.filter(|name| {
            self.ordinary
                .public_nominals
                .as_ref()
                .is_none_or(|public| public.contains(*name))
        });
        let (owner, preferred, id) = if let Some(nominal) = nominal {
            let module = nominal.module_segments().join("/");
            let leaf = nominal.name().to_owned();
            let id = format!("go-nominal-view:{module}.{leaf}");
            (
                GoViewOwner {
                    module,
                    nominal: Some(leaf),
                },
                "View".to_owned(),
                id,
            )
        } else if path.view_boundary {
            let owner = GoViewOwner {
                module: self.site.module_segments().join("/"),
                nominal: None,
            };
            (
                owner,
                format!("{stem}View"),
                format!("go-context-view:{}", path.exact),
            )
        } else {
            return;
        };
        self.ordinary.view(&path.exact, owner, preferred, id);
    }

    fn native_alias(
        &mut self,
        path: &GoFfiAliasPath<'_>,
        parameters: &GoFfiAliasRootParameters,
        native: &GoType,
    ) -> (GoIdentifier, GoFfiAliasRootParameters, String) {
        let parameters = parameters.restrict_to(native, path.shared_alias_owner.is_none());
        let identity = if let Some(owner) = &path.shared_alias_owner {
            let mut binders = BTreeMap::new();
            let kinds = parameters
                .binders
                .iter()
                .enumerate()
                .map(|(position, binder)| {
                    binders.insert(binder.name(), format!("I{position}"));
                    binder.constraint()
                })
                .collect::<Vec<_>>();
            let shape = alpha_go_type(native.as_str(), &binders);
            format!(
                "go-shared-alias:{}.{}:{}:{kinds:?}:{shape}",
                owner.module_segments().join("/"),
                owner.name(),
                path.public
            )
        } else {
            path.exact.clone()
        };
        let spelling = self.ordinary.name(&identity, &path.public);
        if self.ordinary.allocated.is_some() {
            self.ordinary.signature_types.insert(
                path.exact.clone(),
                (
                    format!("{spelling}{}", parameters.arguments()),
                    native.to_string(),
                ),
            );
        }
        // Allocation identities are only used as provisional names during
        // collection. They cannot introduce characters outside Go identifiers.
        let spelling = if self.ordinary.allocated.is_none() && path.shared_alias_owner.is_some() {
            self.ordinary.shared_alias_paths.insert(path.exact.clone());
            path.exact.clone()
        } else {
            spelling
        };
        let alias = GoIdentifier::new(spelling)
            .unwrap_or_else(|error| unreachable!("allocated Go alias name is invalid: {error}"));
        (alias, parameters, identity)
    }

    fn native_signature(
        &mut self,
        path: &GoFfiAliasPath<'_>,
        parameter: &GoPublicParameter<'_, '_>,
    ) -> Result<(), EmitError> {
        let display = self.row_spelling(path);
        let shown = if let Some((name, _)) = display.written_row(path.parameter_root, parameter)? {
            Some(name)
        } else if let GoPublicParameter::Value(value) = parameter
            && let GoFacadeUseView::HostCarrier {
                carrier,
                arguments,
                boundary_type,
            } = value.view().unwrap_or_else(go_facade_invariant)
            && carrier_uses_native_arguments(&carrier, &arguments, &boundary_type)
        {
            Some(display.children_type(value)?.to_string())
        } else {
            None
        };
        if let Some(shown) = shown {
            let native = parameter
                .boundary_type()
                .unwrap_or_else(go_facade_invariant);
            self.ordinary
                .native_signature_types
                .insert(path.exact.clone(), (shown, native.to_string()));
        }
        Ok(())
    }

    fn covered_children(
        &self,
        owner: Option<&QualifiedTypeName>,
    ) -> Result<BTreeMap<usize, QualifiedTypeName>, EmitError> {
        match owner {
            Some(name) => self.applications.closed_row_children(name),
            None => Ok(BTreeMap::new()),
        }
    }

    fn product_children(
        &mut self,
        spelling: &GoFfiAliasPath<'_>,
        product: &super::facade::GoProductUse<'_, '_>,
        owner: Option<&QualifiedTypeName>,
        parameters: &GoFfiAliasRootParameters,
    ) -> Result<(), EmitError> {
        let covered = self.covered_children(owner)?;
        for (index, field) in product.fields().iter().enumerate() {
            let field_name = field.name().as_str();
            let mut path = spelling.child(&format!("field{index}"), field_name);
            if let Some(nominal) = field.payload().transparent_payload_stage_field(index) {
                path.stage_owner = Some(GoStageOwner {
                    nominal: nominal.clone(),
                    stem: format!("{}{field_name}", go_public_component(nominal.name())),
                });
            }
            path.inherit_declared_child(covered.get(&index), field.payload());
            self.value(&path, field.payload(), parameters)?;
        }
        Ok(())
    }

    fn row_spelling<'b>(&'b self, path: &'b GoFfiAliasPath<'_>) -> GoRowSpelling<'b> {
        GoRowSpelling {
            source: path.source,
            names: self.ordinary.allocated.as_ref(),
            applications: self.applications,
        }
    }

    fn index_alias(
        &mut self,
        spelling: &GoFfiAliasPath<'_>,
        index: &GoType,
        root_parameters: &GoFfiAliasRootParameters,
    ) {
        let spelling = self.ordinary.name(
            &format!("Index{}", spelling.exact),
            &format!("{}Index", spelling.public),
        );
        if let Some(previous) = self.visited.insert(spelling.clone(), index.to_string()) {
            assert_eq!(
                previous,
                index.to_string(),
                "one boundary index alias has one semantic index"
            );
        } else {
            if let Some(version) = self.removed_at_version {
                self.out.push_str(&format!("\n// Deprecated: retained only for source compatibility with host declarations removed at signature v{version}.\n"));
            }
            self.out.push_str(&format!(
                "type {spelling}{} = {index}\n",
                root_parameters.declaration()
            ));
            self.package_names.push(spelling);
        }
    }

    fn parameter(
        &mut self,
        spelling: &GoFfiAliasPath<'_>,
        parameter: &GoPublicParameter<'_, '_>,
        root_parameters: &GoFfiAliasRootParameters,
    ) -> Result<(), EmitError> {
        match parameter {
            GoPublicParameter::Value(cursor) => self.value(spelling, cursor, root_parameters),
            GoPublicParameter::Product(product) => {
                let index = product.index_type().unwrap_or_else(go_facade_invariant);
                if let Some(index) = &index {
                    self.claim_compound_view(spelling, product.boundary_type(), index);
                }
                if spelling.view_boundary
                    && let Some(index) = index
                {
                    self.index_alias(spelling, &index, root_parameters);
                }
                let mut named_owner = None;
                if let Some((name, owner)) = self
                    .row_spelling(spelling)
                    .written_row(spelling.parameter_root, parameter)?
                {
                    named_owner = Some(owner);
                    self.ordinary.signature_types.insert(
                        spelling.exact.clone(),
                        (name, product.boundary_type().to_string()),
                    );
                } else if self.removed_at_version.is_some()
                    || needs_go_product_alias(spelling, product)
                {
                    let (alias, alias_parameters, context) =
                        self.native_alias(spelling, root_parameters, product.boundary_type());
                    if let Some(previous) = self
                        .visited
                        .insert(alias.as_str().to_owned(), context.clone())
                    {
                        assert_eq!(
                            previous, context,
                            "one planned Go alias has one native type"
                        );
                    } else {
                        self.out.push('\n');
                        if let Some(version) = self.removed_at_version {
                            self.out.push_str(&format!(
                                "// Deprecated: retained only for source compatibility with host declarations removed at signature v{version}.\n"
                            ));
                        }
                        let displayed = self.row_spelling(spelling).product_type(product)?;
                        let displayed = root_parameters.display_type(
                            &alias_parameters,
                            product.boundary_type(),
                            &displayed,
                        );
                        self.out.push_str(&format!(
                            "type {alias}{} = {displayed}\n",
                            alias_parameters.declaration(),
                        ));
                        self.package_names.push(alias.as_str().to_owned());
                    }
                }
                self.product_children(spelling, product, named_owner.as_ref(), root_parameters)?;
                Ok(())
            }
        }
    }

    fn value(
        &mut self,
        spelling: &GoFfiAliasPath<'_>,
        cursor: &GoFacadeUseRef<'_, '_>,
        root_parameters: &GoFfiAliasRootParameters,
    ) -> Result<(), EmitError> {
        let mut contextual = cursor.clone();
        let view = loop {
            match contextual.view().unwrap_or_else(go_facade_invariant) {
                GoFacadeUseView::Transparent { payload } => contextual = payload,
                view => break view,
            }
        };
        if matches!(
            view,
            GoFacadeUseView::Unit
                | GoFacadeUseView::Bottom
                | GoFacadeUseView::Prepared { .. }
                | GoFacadeUseView::Erased { .. }
                | GoFacadeUseView::Native { .. }
                | GoFacadeUseView::ExactHost { .. }
        ) {
            return Ok(());
        }
        if spelling.view_boundary
            && let Some(index) = cursor
                .index_alias_type()
                .unwrap_or_else(go_facade_invariant)
        {
            self.index_alias(spelling, &index, root_parameters);
        }
        if spelling.view_boundary
            && spelling.helper.is_some()
            && self.ordinary.allocated.is_none()
            && self.removed_at_version.is_none()
            && let Some(index) = cursor.index_type().unwrap_or_else(go_facade_invariant)
        {
            let nominal_member = match self.site.owner() {
                BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. }
                    if spelling.exact.ends_with("_ret") =>
                {
                    Some(newtype)
                }
                BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. }
                    if spelling.exact.ends_with("_arg0") =>
                {
                    Some(newtype)
                }
                _ => None,
            };
            if let Some(newtype) = nominal_member {
                let exact = crate::backends::boundary_facade::QualifiedTypeName::new(
                    self.site.module_segments().to_vec(),
                    newtype,
                )
                .expect("checked Go nominal member owner");
                self.claim_view(spelling, Some(&exact));
            } else {
                match &view {
                    GoFacadeUseView::Product(_)
                    | GoFacadeUseView::Sum(_)
                    | GoFacadeUseView::Function(_)
                    | GoFacadeUseView::Forall(_) => {
                        self.claim_compound_view(
                            spelling,
                            &cursor.boundary_type().unwrap_or_else(go_facade_invariant),
                            &index,
                        );
                    }
                    GoFacadeUseView::HostCarrier { arguments, .. }
                        if arguments.iter().any(|argument| {
                            !matches!(
                                argument.view().unwrap_or_else(go_facade_invariant),
                                GoFacadeUseView::Prepared { .. } | GoFacadeUseView::Erased { .. }
                            )
                        }) =>
                    {
                        self.claim_compound_view(
                            spelling,
                            &cursor.boundary_type().unwrap_or_else(go_facade_invariant),
                            &index,
                        )
                    }
                    GoFacadeUseView::Carrier { carrier, .. } if carrier.is_nullary() => {
                        self.claim_view(spelling, Some(carrier.name()));
                    }
                    _ => {}
                }
            }
        }
        let mut named_path;
        let spelling = if matches!(&view, GoFacadeUseView::Product(_) | GoFacadeUseView::Sum(_))
            && let Some((name, declaration)) = self.row_spelling(spelling).written_row(
                spelling.parameter_root,
                &GoPublicParameter::Value(cursor.clone()),
            )? {
            let native = cursor.boundary_type().unwrap_or_else(go_facade_invariant);
            self.ordinary
                .signature_types
                .insert(spelling.exact.clone(), (name, native.to_string()));
            named_path = spelling.clone();
            named_path.declared_owner = Some(declaration);
            named_path.named_source_payload = true;
            &named_path
        } else {
            spelling
        };
        let cursor = &contextual;
        // Exact host selections and source-owned opaque carriers already
        // have native names. Retained callable aliases preserve their slots.
        if matches!(view, GoFacadeUseView::ExactHost { .. })
            || (self.removed_at_version.is_none()
                && matches!(&view, GoFacadeUseView::Carrier { carrier, .. }
                    if self.ordinary.named_nominal_carriers.contains(carrier.name())))
        {
            return Ok(());
        }
        let shared_path = (!spelling.view_boundary
            && spelling.shared_alias_owner.is_none()
            && matches!(&view, GoFacadeUseView::Product(product)
                if !product.boundary_type().as_str().starts_with("Product[")))
        .then(|| cursor.transparent_payload_owner())
        .flatten()
        .map(|nominal| {
            let mut path = spelling.clone();
            path.public = format!("{}Payload", go_public_component(nominal.name()));
            path.shared_alias_owner = Some(nominal.clone());
            path
        });
        let spelling = shared_path.as_ref().unwrap_or(spelling);
        match view {
            GoFacadeUseView::Sum(sum) => {
                let alias = if spelling.named_source_payload {
                    None
                } else {
                    let (alias, parameters, _) =
                        self.native_alias(spelling, root_parameters, sum.boundary_type());
                    let context = format!("{:?}|{}", cursor.source(), sum.boundary_type());
                    if let Some(previous) = self
                        .visited
                        .insert(alias.as_str().to_owned(), context.clone())
                    {
                        if previous == context {
                            return Ok(());
                        }
                        unreachable!(
                            "the prepared facade assigned stable Go FFI alias `{}` to two \
                         contextual uses",
                            spelling.public
                        );
                    }
                    Some((alias, parameters))
                };
                let covered = self.covered_children(spelling.declared_owner.as_ref())?;
                let mut arm_names = BTreeMap::new();
                for (position, arm) in sum.arms().iter().enumerate() {
                    let suffix = spelling.arm_suffix(arm);
                    let mut child = spelling
                        .child(&format!("{}_value", arm.index()), &format!("{suffix}Value"));
                    let source = if self.retained_presentation {
                        None
                    } else {
                        source_arm_type(
                            arm,
                            spelling.source,
                            self.ordinary.allocated.as_ref(),
                            self.applications,
                        )?
                    };
                    // A generic contextual payload also gives callers its specialized
                    // parameter list, including captured type indices.
                    child.named_source_payload = source.as_ref().is_some_and(|(_, closed)| *closed);
                    child.inherit_declared_child(covered.get(&position), arm.payload());
                    self.value(&child, arm.payload(), root_parameters)?;
                    let Some((_, parameters)) = &alias else {
                        continue;
                    };
                    let case = self.ordinary.name(
                        &format!("{}_{}", spelling.exact, arm.index()),
                        &format!("{}{suffix}", spelling.public),
                    );
                    let constructor = self.ordinary.name(
                        &format!("New{}_{}", spelling.exact, arm.index()),
                        &format!("New{}{suffix}", spelling.public),
                    );
                    let payload = source.map(|(name, _)| name).or_else(|| {
                        self.ordinary
                            .signature_types
                            .get(&child.exact)
                            .filter(|(_, canonical)| canonical == arm.payload_type().as_str())
                            .map(|(name, _)| name.clone())
                    });
                    let payload = payload.map(|payload| {
                        let displayed = GoType::new(payload);
                        root_parameters
                            .display_type(parameters, arm.payload_type(), &displayed)
                            .to_string()
                    });
                    arm_names.insert(arm.index(), (case, constructor, payload));
                }
                let Some((alias, parameters)) = alias else {
                    return Ok(());
                };
                let exact = sum
                    .named_alias(
                        &alias,
                        &parameters.declaration(),
                        &parameters.arguments(),
                        self.removed_at_version,
                        |arm| arm_names[&arm.index()].clone(),
                    )
                    .unwrap_or_else(go_facade_invariant);
                self.out.push('\n');
                self.out.push_str(exact.declaration());
                self.package_names.extend(
                    exact
                        .claims()
                        .iter()
                        .filter(|(scope, _, _)| matches!(scope, GoFacadeScope::Package))
                        .map(|(_, name, _)| name.as_str().to_owned()),
                );
            }
            GoFacadeUseView::ExactHost { .. } => {
                // A declaration such as `type Slot[T any] = T` is rejected by
                // Go. The exact public spelling is already either the live
                // package-root type parameter or the retained deprecated nominal,
                // so emitting an erased replacement would weaken that identity.
            }
            view => {
                let boundary_type = cursor.boundary_type().unwrap_or_else(go_facade_invariant);
                let native = boundary_type.as_str();
                let declared_carrier = matches!(&view, GoFacadeUseView::HostCarrier {carrier, arguments, ..}
                    if carrier_uses_native_arguments(carrier, arguments, &boundary_type));
                if !spelling.named_source_payload
                    && !declared_carrier
                    && native != "Value"
                    && (!native.starts_with("func(") || spelling.view_boundary)
                    && (!matches!(view, GoFacadeUseView::Forall(_))
                        || spelling.view_boundary
                        || spelling.exact.ends_with("_selected"))
                    && (self.removed_at_version.is_some()
                        || !matches!(&view, GoFacadeUseView::Product(product) if !needs_go_product_alias(spelling, product)))
                {
                    let (alias, alias_parameters, identity) =
                        self.native_alias(spelling, root_parameters, &boundary_type);
                    let context = if spelling.shared_alias_owner.is_some() {
                        identity
                    } else {
                        format!("{:?}|{boundary_type}", cursor.source())
                    };
                    if let Some(previous) = self
                        .visited
                        .insert(alias.as_str().to_owned(), context.clone())
                    {
                        assert_eq!(
                            previous, context,
                            "one planned Go alias has one native type"
                        );
                        if spelling.shared_alias_owner.is_none() {
                            return Ok(());
                        }
                    } else {
                        self.out.push('\n');
                        if let Some(version) = self.removed_at_version {
                            self.out.push_str(&format!(
                                "// Deprecated: retained only for source compatibility with host declarations removed at signature v{version}.\n"
                            ));
                        }
                        let declaration = alias_parameters.declaration();
                        let displayed = self.row_spelling(spelling).children_type(cursor)?;
                        let displayed = root_parameters.display_type(
                            &alias_parameters,
                            &boundary_type,
                            &displayed,
                        );
                        self.out
                            .push_str(&format!("type {alias}{declaration} = {displayed}\n"));
                        self.package_names.push(alias.as_str().to_owned());
                    }
                }
                match view {
                    GoFacadeUseView::HostCarrier {
                        carrier, arguments, ..
                    } => {
                        let mut displayed_arguments = Vec::new();
                        let callbacks = arguments
                            .iter()
                            .map(is_value_view_callback)
                            .collect::<Vec<_>>();
                        let unique_callback =
                            callbacks.iter().filter(|&&callback| callback).count() == 1;
                        for (index, argument) in arguments.iter().enumerate() {
                            let helper = if callbacks[index] && unique_callback {
                                "Callback".to_owned()
                            } else {
                                format!("TypeArgument{}", index + 1)
                            };
                            let mut argument_path = spelling.helper_child(
                                &format!("typearg{index}"),
                                &format!("TypeArg{index}"),
                                &helper,
                            );
                            argument_path.view_boundary = true;
                            self.value(&argument_path, argument, root_parameters)?;
                            if declared_carrier && self.ordinary.allocated.is_some() {
                                let native =
                                    argument.boundary_type().unwrap_or_else(go_facade_invariant);
                                let displayed = self
                                    .ordinary
                                    .signature_types
                                    .get(&argument_path.exact)
                                    .filter(|(_, canonical)| canonical == native.as_str())
                                    .map(|(name, _)| GoType::new(name));
                                displayed_arguments.push(match displayed {
                                    Some(ty) => ty,
                                    None => {
                                        self.row_spelling(&argument_path).value_type(argument)?
                                    }
                                });
                            }
                        }
                        if declared_carrier && self.ordinary.allocated.is_some() {
                            let displayed = carrier
                                .applied_type(&displayed_arguments)
                                .unwrap_or_else(go_facade_invariant);
                            self.ordinary.signature_types.insert(
                                spelling.exact.clone(),
                                (displayed.to_string(), boundary_type.to_string()),
                            );
                        }
                    }
                    GoFacadeUseView::Forall(forall) => {
                        let selection = forall.selection();
                        let mut result = spelling.child("result", "Result");
                        if selection.is_some() {
                            result.helper = None;
                        }
                        self.value(&result, forall.result(), root_parameters)?;
                        if let Some((parameter, constraint, selected)) = selection {
                            let owner = self.stage_owner(spelling, cursor);
                            self.claim_stage(
                                spelling,
                                cursor,
                                &forall,
                                (parameter, &constraint, selected),
                                owner.as_ref(),
                            );
                            let mut selected_path =
                                spelling.helper_child("selected", "Selected", "Result");
                            if let Some(mut owner) = owner {
                                owner.stem.push_str("Result");
                                selected_path.stage_owner = Some(owner);
                            }
                            self.value(
                                &selected_path,
                                selected,
                                &root_parameters.with_index(parameter.as_str(), &constraint),
                            )?;
                        }
                    }
                    GoFacadeUseView::Function(function) => {
                        let parameters = function
                            .public_parameters()
                            .unwrap_or_else(go_facade_invariant);
                        let roots = self
                            .row_spelling(spelling)
                            .callback_roots(&function, parameters.len());
                        for (index, (parameter, root)) in parameters.iter().zip(roots).enumerate() {
                            let mut path = spelling.helper_child(
                                &format!("cbarg{index}"),
                                &format!("CallbackArg{index}"),
                                &format!("Argument{}", index + 1),
                            );
                            path.parameter_root = root;
                            if let Some(owner) = &spelling.stage_owner
                                && spelling.exact.ends_with("_selected")
                                && match parameter {
                                    GoPublicParameter::Product(_) => true,
                                    GoPublicParameter::Value(cursor) => matches!(
                                        cursor.view().unwrap_or_else(go_facade_invariant),
                                        GoFacadeUseView::Product(_)
                                    ),
                                }
                            {
                                let input = if parameters.len() == 1 {
                                    "Input".to_owned()
                                } else {
                                    format!("Input{}", index + 1)
                                };
                                path.public =
                                    format!("{}{input}", go_public_component(owner.nominal.name()));
                                path.shared_alias_owner = Some(owner.nominal.clone());
                            }
                            self.parameter(&path, parameter, root_parameters)?;
                        }
                        self.value(
                            &spelling.helper_child("cbret", "CallbackResult", "Result"),
                            function.result(),
                            root_parameters,
                        )?;
                    }
                    GoFacadeUseView::Product(product) => {
                        self.product_children(
                            spelling,
                            &product,
                            spelling.declared_owner.as_ref(),
                            root_parameters,
                        )?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

fn is_value_view_callback(cursor: &GoFacadeUseRef<'_, '_>) -> bool {
    let mut cursor = cursor.clone();
    loop {
        match cursor.view().unwrap_or_else(go_facade_invariant) {
            GoFacadeUseView::Function(_) | GoFacadeUseView::Forall(_) => return true,
            GoFacadeUseView::Transparent { payload } => cursor = payload,
            _ => return false,
        }
    }
}

fn needs_host_methods(facades: &GoFacadeCatalog<'_>) -> bool {
    facades.role_adapters().len() != 0
        || facades.live_sites().any(|site| {
            matches!(
                site.site().id().owner(),
                BoundaryFacadeSiteOwner::HostFunction { .. }
            )
        })
}

fn render_host_interface(
    package: &Package<Routed>,
    facades: &GoFacadeCatalog<'_>,
    names: &GoNames,
    host_methods: &super::history::HostMethods,
    aliases: &FfiAliases,
) -> Result<String, EmitError> {
    let mut out = String::new();
    out.push_str("// Generated by Kio — do not edit by hand.\n\n");
    out.push_str(&format!("package {}\n\n", names.ns));
    if needs_host_methods(facades) {
        out.push_str(&format!(
            "// {} lists the methods your Go type must implement.\n\
             // Pass your implementation to [{}].\n",
            names.host_ty, names.factory
        ));
    } else {
        out.push_str(&format!(
            "// {} requires no methods. Pass struct{{}}{{}} to [{}].\n",
            names.host_ty, names.factory
        ));
    }
    out.push_str(&format!(
        "type {}{} interface {{\n",
        names.host_ty,
        facades.host_binding_declaration()
    ));
    for adapter in facades.role_adapters() {
        out.push_str(&format!(
            "\t{}(value {}) {}\n\t{}(value {}) {}\n",
            adapter.convert_in(),
            adapter.boundary_type(),
            adapter.internal_type(),
            adapter.convert_out(),
            adapter.internal_type(),
            adapter.boundary_type(),
        ));
    }
    for live in facades.live_sites() {
        let BoundaryFacadeSiteOwner::HostFunction { name } = live.site().id().owner() else {
            continue;
        };
        let module = live.site().id().module_segments().join("/");
        let method = host_methods.get(&module, name);
        let entry = live.callable_entry().unwrap_or_else(go_facade_invariant);
        let prefix = ffi_site_prefix(live.site().id());
        let labels = go_parameter_labels(live.site().prepared());
        let mut params = Vec::new();
        for stage in entry.stages() {
            let Some(value) = stage.value_stage() else {
                continue;
            };
            for slot in value
                .public_parameters()
                .unwrap_or_else(go_facade_invariant)
            {
                let index = params.len();
                let native = slot.boundary_type().unwrap_or_else(go_facade_invariant);
                let ty = signature_type(
                    &aliases.signature_types,
                    &format!("{prefix}_arg{index}"),
                    &native,
                );
                let name = labels
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("arg{index}"));
                params.push(format!("{name} {ty}"));
            }
        }
        let returned = entry
            .returned()
            .boundary_type()
            .unwrap_or_else(go_facade_invariant);
        let return_clause = if matches!(
            entry.returned().view().unwrap_or_else(go_facade_invariant),
            super::facade::GoLiveFacadeUseView::Unit
        ) {
            String::new()
        } else {
            format!(
                " {}",
                signature_type(
                    &aliases.signature_types,
                    &format!("{prefix}_ret"),
                    &returned
                )
            )
        };
        out.push_str(&render_doc(
            crate::backends::boundary_docs::callable(package, live.site().prepared()),
            "\t",
        ));
        out.push_str(&format!(
            "\t{method}({}){return_clause}\n",
            params.join(", ")
        ));
    }
    out.push_str("}\n");
    Ok(out)
}

fn signature_type<'a>(
    aliases: &'a BTreeMap<String, (String, String)>,
    slot: &str,
    native: &'a GoType,
) -> &'a str {
    // The alias catalogue can expose a prepared view of a native signature.
    // Only an alias of the emitted canonical type is interchangeable here.
    aliases
        .get(slot)
        .filter(|(_, canonical)| canonical == native.as_str())
        .map_or(native.as_str(), |(alias, _)| alias.as_str())
}

fn go_parameter_labels(
    site: crate::backends::boundary_facade::PreparedBoundaryCallableSite<'_>,
) -> Vec<String> {
    site.presentation()
        .escaped_parameter_names("arg", str::to_owned, usable_go_parameter_label)
}

fn usable_go_parameter_label(name: &str) -> bool {
    GoIdentifier::new(name.to_owned()).is_ok()
        && !matches!(
            name,
            "pkg"
                | "ns"
                | "big"
                | "any"
                | "append"
                | "bool"
                | "byte"
                | "cap"
                | "clear"
                | "close"
                | "comparable"
                | "complex"
                | "complex64"
                | "complex128"
                | "copy"
                | "delete"
                | "error"
                | "false"
                | "float32"
                | "float64"
                | "imag"
                | "int"
                | "int8"
                | "int16"
                | "int32"
                | "int64"
                | "iota"
                | "len"
                | "make"
                | "max"
                | "min"
                | "new"
                | "nil"
                | "panic"
                | "print"
                | "println"
                | "real"
                | "recover"
                | "rune"
                | "string"
                | "true"
                | "uint"
                | "uint8"
                | "uint16"
                | "uint32"
                | "uint64"
                | "uintptr"
        )
}

fn go_facade_invariant<T>(error: super::facade::GoFacadeError) -> T {
    unreachable!("GoFacadeCatalog realization violated its prepared-plan invariant: {error}")
}

/// The Go primitive a `role(r)` host type maps to at the FFI boundary.
/// `i128` / `u128` route through `math/big.Int` (a pointer, since
/// `big.Int` is a mutable struct), which is standard-library and so not
/// a per-backend carve-out (see `specs/backends/go.md` § Atomic types).
pub fn role_to_go_type(role: Role) -> &'static str {
    match role {
        Role::I8 => "int8",
        Role::I16 => "int16",
        Role::I32 => "int32",
        Role::I64 => "int64",
        Role::I128 => "*big.Int",
        Role::U8 => "uint8",
        Role::U16 => "uint16",
        Role::U32 => "uint32",
        Role::U64 => "uint64",
        Role::U128 => "*big.Int",
        Role::F32 => "float32",
        Role::F64 => "float64",
        Role::Bool => "bool",
        Role::Str => "string",
    }
}

#[derive(Default)]
struct FacadeExportTree {
    children: BTreeMap<ExportSelector, FacadeExportTree>,
    exports: Vec<FacadeExportEntry>,
}

impl FacadeExportTree {
    fn claim_receiver_types(
        &self,
        path: &mut Vec<ExportSelector>,
        claims: &mut BTreeMap<String, crate::backends::public_names::PublicNameClaim>,
    ) {
        for (selector, child) in &self.children {
            path.push(selector.clone());
            let claim = export_receiver_claim(path);
            claims.insert(claim.id.clone(), claim);
            child.claim_receiver_types(path, claims);
            path.pop();
        }
    }
}

struct FacadeExportEntry {
    leaf: String,
    site: BoundaryFacadeSiteId,
}

fn collect_facade_export_namespaces(
    facades: &GoFacadeCatalog<'_>,
    view_owners: &BTreeSet<GoViewOwner>,
) -> Result<FacadeExportTree, EmitError> {
    let mut root = FacadeExportTree::default();

    // Inventory entries create type handles even when the surface is opaque
    // and therefore has no callable site.
    for public in facades.public_newtypes() {
        let module = public.name().module_segments().join("/");
        facade_export_ns_node(&mut root, &module)
            .children
            .entry(ExportSelector::Type(public.name().name().to_owned()))
            .or_default();
    }

    for live in facades.live_sites() {
        let site = live.site().id();
        let module = site.module_segments().join("/");
        match site.owner() {
            BoundaryFacadeSiteOwner::HostFunction { .. } => {}
            BoundaryFacadeSiteOwner::ExportedFunction { name } => {
                facade_export_ns_node(&mut root, &module)
                    .exports
                    .push(FacadeExportEntry {
                        leaf: name.clone(),
                        site: site.clone(),
                    });
            }
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
            | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
                facade_export_ns_node(&mut root, &module)
                    .children
                    .entry(ExportSelector::Type(newtype.clone()))
                    .or_default()
                    .exports
                    .push(FacadeExportEntry {
                        leaf: member.clone(),
                        site: site.clone(),
                    });
            }
        }
    }

    for owner in view_owners {
        let node = facade_export_ns_node(&mut root, &owner.module);
        if let Some(nominal) = &owner.nominal {
            node.children
                .entry(ExportSelector::Type(nominal.clone()))
                .or_default();
        }
    }

    fn normalize(node: &mut FacadeExportTree) -> Result<(), EmitError> {
        node.exports
            .sort_by(|left, right| left.site.cmp(&right.site));
        for pair in node.exports.windows(2) {
            if pair[0].leaf == pair[1].leaf {
                unreachable!(
                    "PreparedBoundaryCallableSites assigned Go export selector `{}` to two live \
                     sites",
                    pair[0].leaf
                );
            }
        }
        for child in node.children.values_mut() {
            normalize(child)?;
        }
        Ok(())
    }
    normalize(&mut root)?;
    Ok(root)
}

fn facade_export_ns_node<'a>(
    root: &'a mut FacadeExportTree,
    module: &str,
) -> &'a mut FacadeExportTree {
    let mut node = root;
    for segment in module.split('/') {
        node = node
            .children
            .entry(ExportSelector::Module(segment.to_owned()))
            .or_default();
    }
    node
}

const PUBLIC_RUNTIME_NAMES: [(&str, &str); 10] = [
    ("Value", "canonical erased boundary value"),
    ("View", "typed native value view"),
    ("UnitView", "Kio unit value view"),
    ("UnitIndex", "exact Kio unit index"),
    ("Prepared", "statically indexed canonical boundary value"),
    ("TypeStage", "statically indexed delayed type selection"),
    ("AtomIndex", "abstract native atom index"),
    ("PrepareAtom", "statically indexed native atom construction"),
    ("Atom", "abstract native atom construction"),
    ("NativeAtom", "abstract native atom recovery"),
];

fn validate_package_names(
    package: &Package<Routed>,
    facades: &GoFacadeCatalog<'_>,
    exports: &FacadeExportTree,
    aliases: &FfiAliases,
    names: &GoNames,
    return_names: &crate::backends::return_names::ReturnNames,
    host_methods: &super::history::HostMethods,
) -> Result<(), EmitError> {
    let mut claims = BTreeMap::<(String, String), String>::new();
    let mut claim = |scope: String, name: String, owner: String| -> Result<(), EmitError> {
        let key = (scope.clone(), name.clone());
        if let Some(previous) = claims.insert(key, owner.clone())
            && previous != owner
        {
            unreachable!(
                "the validated Go namespace codecs and complete immutable claim inventory must be \
                 collision-free; `{name}` in {scope} was claimed by both {previous} and {owner}"
            );
        }
        Ok(())
    };

    for (scope, name, owner) in facades.claims().iter() {
        let scope = match scope {
            GoFacadeScope::Package => "package".to_owned(),
            GoFacadeScope::ProductFields(shell) => format!("type:{shell:?}"),
        };
        claim(scope, name.as_str().to_owned(), format!("facade:{owner:?}"))?;
    }
    for (name, owner) in [
        (names.handle.as_str(), "package handle"),
        (names.host_ty.as_str(), "host interface"),
        (names.factory.as_str(), "package factory"),
        ("kioAtom", "abstract native atom storage"),
        ("kioNative", "native atom recovery"),
        ("kioDeferred", "deferred abstract value transport"),
        ("kioDeferredBody", "deferred body value construction"),
        ("kioDeferredNative", "deferred native value construction"),
        (
            "kioAttachDeferredBody",
            "deferred body conversion attachment",
        ),
        (
            "kioAttachDeferredNative",
            "deferred native conversion attachment",
        ),
        ("kioDeferredBodyValue", "deferred body conversion"),
        ("kioDeferredNativeValue", "deferred native conversion"),
        ("kioDeferredArrow", "deferred function transport"),
        ("kioArrowArguments", "deferred function native arguments"),
        ("kioMarkArrow", "deferred function construction"),
        ("kioMarkArrow0", "deferred nullary function construction"),
        ("kioMarkArrow1", "deferred unary function construction"),
        ("kioArrowNative", "deferred function native view"),
        ("kioArrowReflect", "deferred function reflected view"),
        ("kioNativeReflect", "deferred native materialization"),
        ("kioDeferredProduct", "deferred product transport"),
        ("kioProductBody", "deferred product body view"),
        ("kioProductNative", "deferred product native view"),
        ("kioSealedValue", "unexposed nominal envelope"),
        ("kioNominalPayload", "resolved nominal projection"),
        ("kioProductSlots", "runtime product expansion"),
        ("kioProductSlot", "runtime product projection"),
        ("kioSumPayload", "runtime sum projection"),
        ("kioSumInject", "runtime sum injection"),
    ]
    .into_iter()
    .chain(PUBLIC_RUNTIME_NAMES)
    {
        claim("package".to_owned(), name.to_owned(), owner.to_owned())?;
    }
    for alias in &aliases.package_names {
        claim(
            "package".to_owned(),
            alias.clone(),
            format!("stable FFI alias `{alias}`"),
        )?;
    }
    for carrier in facades.parametric_host_carriers() {
        claim(
            "package".to_owned(),
            carrier.public_type().as_str().to_owned(),
            format!("parameterized host carrier `{:?}`", carrier.name()),
        )?;
        claim(
            "package".to_owned(),
            carrier.native_constructor().as_str().to_owned(),
            format!("parameterized host adapter `{:?}`", carrier.name()),
        )?;
    }
    for retained in facades.retained_host_types() {
        claim(
            "package".to_owned(),
            retained.public_type().as_str().to_owned(),
            format!("retained host type `{:?}`", retained.name()),
        )?;
    }

    fn walk_exports(
        node: &FacadeExportTree,
        path: &mut Vec<ExportSelector>,
        return_names: &crate::backends::return_names::ReturnNames,
        claim: &mut impl FnMut(String, String, String) -> Result<(), EmitError>,
    ) -> Result<(), EmitError> {
        let receiver = if path.is_empty() {
            "handle".to_owned()
        } else {
            return_names
                .claim(&export_receiver_claim(path).id)
                .to_owned()
        };
        if !path.is_empty() {
            claim(
                "package".to_owned(),
                receiver.clone(),
                format!("export namespace {path:?}"),
            )?;
            claim(
                format!("selector:{receiver}"),
                "pkg".to_owned(),
                "package back-pointer".to_owned(),
            )?;
        }
        for entry in &node.exports {
            claim(
                format!("selector:{receiver}"),
                allocated_export_method(entry, return_names).to_owned(),
                format!("export site {:?}", entry.site),
            )?;
        }
        for (selector, child) in &node.children {
            let field = allocated_export_selector(path, selector, return_names);
            claim(
                format!("selector:{receiver}"),
                field,
                format!("export child {selector:?}"),
            )?;
            path.push(selector.clone());
            walk_exports(child, path, return_names, claim)?;
            path.pop();
        }
        Ok(())
    }
    walk_exports(exports, &mut Vec::new(), return_names, &mut claim)?;
    claim(
        "selector:handle".to_owned(),
        "host".to_owned(),
        "host storage".to_owned(),
    )?;

    for (module, entry) in package.modules() {
        for item in &entry.module.items {
            if let crate::ast::Item::FnDef(function) = item {
                claim(
                    "selector:handle".to_owned(),
                    module_fn_method_name(module, &function.name),
                    format!("body function `{module}.{}`", function.name),
                )?;
            }
        }
    }
    for live in facades.live_sites() {
        if let BoundaryFacadeSiteOwner::HostFunction { name } = live.site().id().owner() {
            let module = live.site().id().module_segments().join("/");
            claim(
                format!("selector:{}", names.host_ty),
                host_methods.get(&module, name).to_owned(),
                format!("host site {:?}", live.site().id()),
            )?;
        }
    }
    for adapter in facades.role_adapters() {
        for (method, direction) in [
            (adapter.convert_in(), "into body"),
            (adapter.convert_out(), "out of body"),
        ] {
            claim(
                format!("selector:{}", names.host_ty),
                method.as_str().to_owned(),
                format!("role adapter {direction} for {:?}", adapter.name()),
            )?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct GoExportNames<'a> {
    method_type_names: &'a BTreeSet<String>,
    selectors: &'a crate::backends::return_names::ReturnNames,
    aliases: &'a FfiAliases,
}

fn render_facade_pkg_go(
    package: &Package<Routed>,
    roles: &HostRoleTable,
    facades: &GoFacadeCatalog<'_>,
    exports: &FacadeExportTree,
    names: &GoNames,
    export_names: GoExportNames<'_>,
    host_methods: &super::history::HostMethods,
) -> Result<(String, super::facade::GoBodyRequirements), EmitError> {
    let mut out = String::new();
    out.push_str("// Generated by Kio — do not edit by hand.\n\n");
    out.push_str(&format!("package {}\n\n", names.ns));
    render_facade_export_types(
        package,
        exports,
        &mut Vec::new(),
        facades,
        names,
        export_names,
        &mut out,
    )?;
    out.push_str(&render_facade_package_struct(
        exports,
        facades,
        names,
        export_names.selectors,
    ));
    out.push_str(&render_facade_factory(
        exports,
        facades,
        names,
        export_names.selectors,
    ));

    let module_pieces: Result<Vec<(String, super::facade::GoBodyRequirements)>, EmitError> =
        crate::maybe_into_par_iter!(package.modules().collect::<Vec<_>>())
            .map(|(module_key, entry)| {
                render_module_fns(
                    module_key,
                    entry,
                    roles,
                    package,
                    facades,
                    names,
                    host_methods,
                )
            })
            .collect();
    let mut module_pieces = module_pieces?;
    module_pieces.sort_by(|left, right| left.0.cmp(&right.0));
    let mut requirements = super::facade::GoBodyRequirements::default();
    for (piece, module_requirements) in module_pieces {
        out.push_str(&piece);
        requirements
            .merge(module_requirements)
            .unwrap_or_else(go_facade_invariant);
    }
    Ok((out, requirements))
}

fn render_facade_export_types(
    package: &Package<Routed>,
    node: &FacadeExportTree,
    path: &mut Vec<ExportSelector>,
    facades: &GoFacadeCatalog<'_>,
    names: &GoNames,
    export_names: GoExportNames<'_>,
    out: &mut String,
) -> Result<(), EmitError> {
    for (selector, child) in &node.children {
        path.push(selector.clone());
        render_facade_export_types(package, child, path, facades, names, export_names, out)?;
        path.pop();
    }

    if path.is_empty() {
        for entry in &node.exports {
            out.push_str(&render_facade_export_method(
                package,
                "pkg",
                &names.handle_ptr(&facades.host_binding_arguments()),
                entry,
                facades,
                export_names,
            )?);
        }
        return Ok(());
    }

    let ty = export_names
        .selectors
        .claim(&export_receiver_claim(path).id);
    let type_parameters = facades.host_binding_declaration();
    let type_arguments = facades.host_binding_arguments();
    let mut fields = vec![("pkg".to_owned(), names.handle_ptr(&type_arguments))];
    for selector in node.children.keys() {
        let mut child_path = path.clone();
        child_path.push(selector.clone());
        fields.push((
            allocated_export_selector(path, selector, export_names.selectors),
            format!(
                "{}{type_arguments}",
                export_names
                    .selectors
                    .claim(&export_receiver_claim(&child_path).id)
            ),
        ));
    }
    out.push_str(&render_go_struct(
        &format!("{ty}{type_parameters}"),
        &fields,
    ));
    out.push('\n');
    for entry in &node.exports {
        out.push_str(&render_facade_export_method(
            package,
            "ns",
            &format!("{ty}{type_arguments}"),
            entry,
            facades,
            export_names,
        )?);
    }
    Ok(())
}

fn render_facade_package_struct(
    root: &FacadeExportTree,
    facades: &GoFacadeCatalog<'_>,
    names: &GoNames,
    return_names: &crate::backends::return_names::ReturnNames,
) -> String {
    let type_parameters = facades.host_binding_declaration();
    let type_arguments = facades.host_binding_arguments();
    let mut fields = vec![(
        "host".to_owned(),
        format!("{}{type_arguments}", names.host_ty),
    )];
    for selector in root.children.keys() {
        fields.push((
            allocated_export_selector(&[], selector, return_names),
            format!(
                "{}{type_arguments}",
                return_names.claim(&export_receiver_claim(std::slice::from_ref(selector)).id)
            ),
        ));
    }
    let mut out = if fields.len() == 1 {
        format!(
            "// {} holds the host supplied to [{}].\n",
            names.handle, names.factory
        )
    } else {
        format!(
            "// {} exposes the modules you can use after calling [{}].\n// Use its exported fields to call their functions.\n",
            names.handle, names.factory,
        )
    };
    out.push_str(&render_go_struct(
        &format!("{}{type_parameters}", names.handle),
        &fields,
    ));
    out.push('\n');
    out
}

fn render_facade_factory(
    root: &FacadeExportTree,
    facades: &GoFacadeCatalog<'_>,
    names: &GoNames,
    return_names: &crate::backends::return_names::ReturnNames,
) -> String {
    let type_parameters = facades.host_binding_declaration();
    let type_arguments = facades.host_binding_arguments();
    let needs_methods = needs_host_methods(facades);
    let mut out = if needs_methods {
        format!(
            "// {} connects a [{}] implementation to a new [{}].\n\
             // Keep the result to make calls that share the same host.\n",
            names.factory, names.host_ty, names.handle,
        )
    } else {
        format!(
            "// {} creates a [{}] without any host operations.\n",
            names.factory, names.handle
        )
    };
    if !type_arguments.is_empty() {
        out.push_str(&format!(
            "// Choose a Go type for each type parameter in {}{type_arguments}.\n",
            names.factory,
        ));
    }
    if !needs_methods {
        out.push_str(&format!(
            "// Call {}{type_arguments}(struct{{}}{{}}).\n",
            names.factory
        ));
    }
    out.push_str(&format!(
        "func {}{}(host {}{}) {} {{\n\tpkg := &{}{}{{host: host}}\n",
        names.factory,
        type_parameters,
        names.host_ty,
        type_arguments,
        names.handle_ptr(&type_arguments),
        names.handle,
        type_arguments,
    ));
    let mut path = Vec::new();
    wire_facade_namespace_pointers(root, &mut path, return_names, &mut out);
    out.push_str("\treturn pkg\n}\n\n");
    out
}

fn wire_facade_namespace_pointers(
    node: &FacadeExportTree,
    path: &mut Vec<ExportSelector>,
    return_names: &crate::backends::return_names::ReturnNames,
    out: &mut String,
) {
    for (selector, child) in &node.children {
        path.push(selector.clone());
        let selectors = path
            .iter()
            .enumerate()
            .map(|(index, selector)| {
                allocated_export_selector(&path[..index], selector, return_names)
            })
            .collect::<Vec<_>>()
            .join(".");
        out.push_str(&format!("\tpkg.{selectors}.pkg = pkg\n"));
        wire_facade_namespace_pointers(child, path, return_names, out);
        path.pop();
    }
}

struct FacadeFreshNames {
    next: usize,
    host_expression: String,
}

impl FacadeFreshNames {
    fn new(host_expression: impl Into<String>) -> Self {
        Self {
            next: 0,
            host_expression: host_expression.into(),
        }
    }
}

impl GoFreshNames for FacadeFreshNames {
    fn fresh(&mut self, class: &'static str) -> String {
        let index = self.next;
        self.next += 1;
        format!("__kio_{class}{index}")
    }

    fn host_expression(&self) -> &str {
        &self.host_expression
    }
}

enum GoLiveExportEntry<'site, 'source> {
    Function(GoLiveCallableEntry<'site, 'source>),
    Newtype(GoLiveNewtypeMemberEntry<'site, 'source>),
}

impl<'site, 'source> GoLiveExportEntry<'site, 'source> {
    fn public_parameters(&self) -> Vec<GoPublicParameter<'site, 'source>> {
        match self {
            Self::Function(entry) => {
                let mut parameters = Vec::new();
                for stage in entry.stages() {
                    if let Some(value) = stage.value_stage() {
                        parameters.extend(
                            value
                                .public_parameters()
                                .unwrap_or_else(go_facade_invariant),
                        );
                    }
                }
                parameters
            }
            Self::Newtype(member) => member
                .public_parameters()
                .unwrap_or_else(go_facade_invariant),
        }
    }

    fn result(&self) -> &GoLiveFacadeUseRef<'site, 'source> {
        match self {
            Self::Function(entry) => entry.returned(),
            Self::Newtype(member) => member.result(),
        }
    }
}

fn render_facade_export_method(
    source_package: &Package<Routed>,
    receiver: &str,
    receiver_type: &str,
    export: &FacadeExportEntry,
    facades: &GoFacadeCatalog<'_>,
    export_names: GoExportNames<'_>,
) -> Result<String, EmitError> {
    let site = facades.site(&export.site).unwrap_or_else(|| {
        unreachable!("the Go export tree contains only sites from its GoFacadeCatalog")
    });
    let live = site.live().unwrap_or_else(|| {
        unreachable!("the Go export tree contains only live prepared facade sites")
    });
    let semantic_entry = site.callable_entry().unwrap_or_else(go_facade_invariant);
    let native_function = matches!(
        export.site.owner(),
        BoundaryFacadeSiteOwner::ExportedFunction { .. }
    );
    let mut uses_native_indices = false;
    let mut heads = Vec::new();
    let mut written = Vec::new();
    for (index, stage) in semantic_entry
        .stages()
        .iter()
        .filter_map(|stage| stage.type_stage())
        .enumerate()
    {
        let (name, constraint) =
            if native_function && site.native_type_parameter(index, &stage.binder().kind) {
                uses_native_indices = true;
                (format!("KioT{index}"), "any".to_owned())
            } else {
                (format!("KioI{index}"), stage.index_constraint())
            };
        if native_function
            && let Some(label) = site
                .prepared()
                .presentation()
                .type_parameter_label(stage.id())
        {
            written.push((index, super::history::host_type_component(label)));
        }
        heads.push((name, constraint));
    }
    let selected = !heads.is_empty();
    let renamed = if written.is_empty() {
        BTreeMap::new()
    } else {
        let names = crate::backends::public_names::lexical_names(
            &written,
            BTreeSet::new(),
            |name| {
                export_names.method_type_names.contains(name)
                    || heads.iter().any(|(canonical, _)| canonical == name)
            },
            |_| Vec::new(),
        );
        written
            .iter()
            .zip(names)
            .map(|(&(index, _), name)| (heads[index].0.as_str(), name))
            .collect::<BTreeMap<_, _>>()
    };
    let project_type = |ty: &str| {
        if renamed.is_empty() {
            ty.to_owned()
        } else {
            alpha_go_type(ty, &renamed)
        }
    };
    let entry = match export.site.owner() {
        BoundaryFacadeSiteOwner::ExportedFunction { .. } => GoLiveExportEntry::Function(
            if selected {
                live.native_callable_entry()
            } else {
                live.callable_entry()
            }
            .unwrap_or_else(go_facade_invariant),
        ),
        BoundaryFacadeSiteOwner::NewtypeConstructor { .. }
        | BoundaryFacadeSiteOwner::NewtypeProjector { .. } => GoLiveExportEntry::Newtype(
            (if selected {
                live.selected_newtype_member_entry()
            } else {
                live.newtype_member_entry()
            })
            .unwrap_or_else(go_facade_invariant),
        ),
        BoundaryFacadeSiteOwner::HostFunction { .. } => {
            unreachable!("Go export-tree collection excludes prepared host-function sites");
        }
    };
    let method = allocated_export_method(export, export_names.selectors);
    let package = if receiver == "pkg" { "pkg" } else { "ns.pkg" };
    let prefix = ffi_site_prefix(site.id());
    let labels = match &entry {
        GoLiveExportEntry::Function(_) => go_parameter_labels(site.prepared()),
        GoLiveExportEntry::Newtype(_) => Vec::new(),
    };
    let contextual_aliases = if uses_native_indices {
        &export_names.aliases.native_signature_types
    } else {
        &export_names.aliases.signature_types
    };

    let mut parameters = Vec::new();
    let mut arguments = Vec::new();
    for cursor in entry.public_parameters() {
        let index = arguments.len();
        let name = labels
            .get(index)
            .cloned()
            .unwrap_or_else(|| format!("arg{index}"));
        let native = cursor.boundary_type().unwrap_or_else(go_facade_invariant);
        let ty = signature_type(contextual_aliases, &format!("{prefix}_arg{index}"), &native);
        parameters.push(format!("{name} {}", project_type(ty)));
        arguments.push(name);
    }
    let returned_type = entry
        .result()
        .boundary_type()
        .unwrap_or_else(go_facade_invariant);
    let rendered_result =
        signature_type(contextual_aliases, &format!("{prefix}_ret"), &returned_type);
    let mut body = GoBlock::default();
    let mut fresh = FacadeFreshNames::new(format!("{package}.host"));

    let internal = match &entry {
        GoLiveExportEntry::Function(callable) => {
            let BoundaryFacadeSiteOwner::ExportedFunction { name } = export.site.owner() else {
                unreachable!("only exported functions mint ordinary export entries")
            };
            let module = export.site.module_segments().join("/");
            let mut callee = format!("{package}.{}", module_fn_method_name(&module, name));
            let mut argument_offset = 0usize;
            for stage in callable.stages() {
                if let Some(stage) = stage.type_stage() {
                    callee = facade_skin::invoke_type_stage(stage, &callee, &mut body, &mut fresh);
                } else if let Some(stage) = stage.value_stage() {
                    let end = argument_offset + stage.public_parameter_count();
                    let stage_arguments =
                        arguments.get(argument_offset..end).unwrap_or_else(|| {
                            unreachable!(
                                "the prepared Go export stages partition their public argument \
                                 inventory"
                            )
                        });
                    callee = facade_skin::invoke_value_stage(
                        stage,
                        &callee,
                        stage_arguments,
                        &mut body,
                        &mut fresh,
                    )
                    .unwrap_or_else(go_skin_invariant);
                    argument_offset = end;
                }
            }
            if argument_offset != arguments.len() {
                unreachable!(
                    "the prepared Go export stages must consume their complete public argument \
                     inventory"
                );
            }
            callee
        }
        GoLiveExportEntry::Newtype(member) => {
            let nominal = match export.site.owner() {
                BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. }
                | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. } => {
                    crate::backends::boundary_facade::QualifiedTypeName::new(
                        export.site.module_segments().to_vec(),
                        newtype.clone(),
                    )
                    .expect("a prepared newtype member has an exact nominal identity")
                }
                _ => unreachable!("a newtype entry has a newtype owner"),
            };
            invoke_newtype_member(member, &nominal, facades, &arguments, &mut body, &mut fresh)?
        }
    };
    let returned = facade_skin::convert(
        entry.result(),
        &internal,
        FfiDir::Out,
        &mut body,
        &mut fresh,
    )
    .unwrap_or_else(go_skin_invariant);
    body.line(format!("return {returned}"));

    // Canonical binders remain local to the conversion body: prepared
    // context keys and their checked carrier instantiations keep one spelling.
    let mut local_types = String::new();
    if !renamed.is_empty() {
        let body_identifiers = body
            .source
            .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .collect::<BTreeSet<_>>();
        for (canonical, presented) in &renamed {
            if body_identifiers.contains(canonical) {
                local_types.push_str(&format!("type {canonical} = {presented}\n"));
            }
        }
    }
    let rendered_result = project_type(rendered_result);
    let documentation = render_doc(
        crate::backends::boundary_docs::callable(source_package, site.prepared()),
        "",
    );
    let declaration = if selected {
        format!(
            "func ({receiver} {receiver_type}) {method}[{}]",
            heads
                .iter()
                .map(|(canonical, constraint)| {
                    let name = renamed.get(canonical.as_str()).unwrap_or(canonical);
                    format!("{name} {constraint}")
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        format!("func ({receiver} {receiver_type}) {method}")
    };
    Ok(format!(
        "{documentation}{declaration}({}) {rendered_result} {{\n{}}}\n\n",
        parameters.join(", "),
        indent_go_source(&format!("{local_types}{}", body.source)),
    ))
}

/// Invoke the erased constructor/projector body selected by one nominal-derived live
/// newtype-member capability. Declaration-owned universal and existential
/// constructor heads remain real nullary body stages and are replayed before
/// the value head. Only the capability's existential-projector variant adds
/// the validated continuation cut; an ordinary Church-shaped payload stays a
/// one-argument projector returning its function value.
fn invoke_newtype_member(
    member: &GoLiveNewtypeMemberEntry<'_, '_>,
    nominal: &crate::backends::boundary_facade::QualifiedTypeName,
    facades: &GoFacadeCatalog<'_>,
    arguments: &[String],
    body: &mut GoBlock,
    fresh: &mut FacadeFreshNames,
) -> Result<String, EmitError> {
    let entry = member.entry();
    let mut groups = Vec::with_capacity(entry.stages().len());
    let mut value_stage = None;
    for stage in entry.stages() {
        if stage.type_stage().is_some() {
            groups.push(Vec::new());
            continue;
        }
        let value = stage.value_stage().unwrap_or_else(|| {
            unreachable!("every prepared newtype callable head is either type- or value-valued")
        });
        if value_stage.replace(value).is_some() {
            unreachable!("a prepared newtype-member callable has exactly one value stage");
        }
        let source_groups = value.source_groups().unwrap_or_else(go_facade_invariant);
        groups.push(
            (0..source_groups.len())
                .map(|index| format!("__kio_member_arg{index}"))
                .collect(),
        );
    }
    let Some(value_stage) = value_stage else {
        unreachable!("a prepared newtype-member callable has exactly one value stage");
    };
    let params = groups
        .iter()
        .find(|group| !group.is_empty())
        .cloned()
        .unwrap_or_default();
    let result = match member {
        GoLiveNewtypeMemberEntry::Constructor(_) => facades.construct_nominal(
            nominal,
            params.first().map(String::as_str).unwrap_or("Unit{}"),
        ),
        GoLiveNewtypeMemberEntry::Projector(_) => {
            let receiver = params.first().unwrap_or_else(|| {
                unreachable!("a prepared newtype projector has one receiver source parameter")
            });
            facades.project_nominal(nominal, receiver, fresh.host_expression())
        }
        GoLiveNewtypeMemberEntry::ExistentialProjector(projector) => {
            let payload = params.first().unwrap_or_else(|| {
                unreachable!("a prepared existential projector has one receiver source parameter")
            });
            render_existential_projector_value(
                projector,
                &facades.project_nominal(nominal, payload, fresh.host_expression()),
                fresh.host_expression(),
            )?
        }
    };
    let mut deepest = GoBlock::default();
    deepest.line(format!("return {result}"));
    let mut callee = render_curried_closure(&groups, deepest);
    let mut argument_offset = 0usize;
    let declaration_argument_count = value_stage.public_parameter_count();
    for stage in entry.stages() {
        if let Some(type_stage) = stage.type_stage() {
            callee = facade_skin::invoke_type_stage(type_stage, &callee, body, fresh);
        } else if let Some(value_stage) = stage.value_stage() {
            let end = argument_offset + value_stage.public_parameter_count();
            let stage_arguments = arguments.get(argument_offset..end).unwrap_or_else(|| {
                unreachable!(
                    "the prepared Go newtype stage partitions its declaration argument inventory"
                )
            });
            callee =
                facade_skin::invoke_value_stage(value_stage, &callee, stage_arguments, body, fresh)
                    .unwrap_or_else(go_skin_invariant);
            argument_offset = end;
        }
    }
    if argument_offset != declaration_argument_count {
        unreachable!(
            "the prepared Go newtype stages consume their complete declaration argument inventory"
        );
    }
    match member {
        GoLiveNewtypeMemberEntry::Constructor(_) | GoLiveNewtypeMemberEntry::Projector(_) => {
            if arguments.len() != declaration_argument_count {
                unreachable!(
                    "an ordinary prepared newtype member exposes exactly its declaration arguments"
                );
            }
            Ok(callee)
        }
        GoLiveNewtypeMemberEntry::ExistentialProjector(projector) => {
            let continuation_arguments = arguments
                .get(declaration_argument_count..)
                .unwrap_or_else(|| {
                    unreachable!(
                        "a prepared existential projector appends its continuation after all \
                         declaration arguments"
                    )
                });
            if continuation_arguments.len() != 1 {
                unreachable!(
                    "a prepared existential projector exposes exactly one public continuation"
                );
            }
            invoke_existential_projector_cut(
                projector,
                &callee,
                &continuation_arguments[0],
                body,
                fresh,
            )
        }
    }
}

/// Build the internal CPS result promised by a validated existential
/// projector. The public continuation is converted separately through its
/// live cursor; this erased closure applies the cursor's exact existential
/// Foralls and one-source payload Function when the CPS value is invoked.
fn render_existential_projector_value(
    projector: &GoLiveExistentialProjectorEntry<'_, '_>,
    payload: &str,
    host: &str,
) -> Result<String, EmitError> {
    let continuation = "__kio_member_continuation".to_owned();
    let result = render_existential_continuation_call(
        projector.continuation(),
        &continuation,
        payload,
        host,
    )?;
    let mut continuation_body = GoBlock::default();
    continuation_body.line(format!("return {result}"));
    let continuation_closure = render_go_closure(&[continuation], &continuation_body);

    let mut selected_body = GoBlock::default();
    selected_body.line(format!("return any({continuation_closure})"));
    Ok(format!("any({})", render_go_closure(&[], &selected_body)))
}

fn invoke_existential_projector_cut(
    projector: &GoLiveExistentialProjectorEntry<'_, '_>,
    expression: &str,
    continuation: &str,
    body: &mut GoBlock,
    fresh: &mut FacadeFreshNames,
) -> Result<String, EmitError> {
    let outer = match projector
        .entry()
        .returned()
        .view()
        .unwrap_or_else(go_facade_invariant)
    {
        super::facade::GoLiveFacadeUseView::Forall { result, .. } => result,
        _ => {
            unreachable!(
                "a validated prepared existential projector result starts with its selected-result \
                 type stage"
            );
        }
    };
    let selected_callee = fresh.fresh("existential_selected_callee");
    body.line(format!("var {selected_callee} any"));
    body.line(format!(
        "{selected_callee} = kioDeferredBodyValue({}, {expression}).(func() any)()",
        fresh.host_expression()
    ));

    let (layout, slots) = match outer.view().unwrap_or_else(go_facade_invariant) {
        super::facade::GoLiveFacadeUseView::Function { layout, slots, .. } => (layout, slots),
        _ => {
            unreachable!(
                "a validated prepared existential projector selected-result stage is callable"
            );
        }
    };
    if layout.source_param_count() != 1
        || layout.body_abi_arity() != 1
        || layout.facade_slot_count() != 1
        || layout.source_params().len() != 1
        || layout.source_params()[0].facade_slots() != (0..1)
        || layout.source_params()[0].adapter() != CallableSourceParamAdapter::Identity
        || slots.len() != 1
    {
        unreachable!(
            "the prepared existential projector outer CPS stage has one identity continuation \
             source"
        );
    }

    let converted = facade_skin::convert(
        projector.continuation(),
        continuation,
        FfiDir::In,
        body,
        fresh,
    )
    .unwrap_or_else(go_skin_invariant);
    let result = fresh.fresh("existential_result");
    body.line(format!("var {result} any"));
    body.line(format!(
        "{result} = kioDeferredBodyValue({}, {selected_callee}).(func(any) any)({converted})",
        fresh.host_expression()
    ));
    Ok(result)
}

fn render_existential_continuation_call(
    cursor: &GoLiveFacadeUseRef<'_, '_>,
    continuation: &str,
    payload: &str,
    host: &str,
) -> Result<String, EmitError> {
    let mut cursor = cursor.clone();
    let mut callee = continuation.to_owned();
    loop {
        match cursor.view().unwrap_or_else(go_facade_invariant) {
            super::facade::GoLiveFacadeUseView::Forall { result, .. } => {
                callee = format!("kioDeferredBodyValue({host}, {callee}).(func() any)()");
                cursor = result;
            }
            super::facade::GoLiveFacadeUseView::Function { layout, slots, .. } => {
                if layout.source_param_count() == 0
                    && layout.body_abi_arity() == 0
                    && layout.facade_slot_count() == 0
                    && layout.source_params().is_empty()
                    && slots.is_empty()
                {
                    return Ok(format!(
                        "kioDeferredBodyValue({host}, {callee}).(func() any)()"
                    ));
                }
                if layout.source_param_count() != 1
                    || layout.body_abi_arity() != 1
                    || layout.facade_slot_count() != slots.len()
                    || layout.source_params().len() != 1
                    || layout.source_params()[0].facade_slots() != (0..slots.len())
                {
                    unreachable!(
                        "the prepared existential projector continuation has one source payload \
                         layout"
                    );
                }
                let argument = match layout.source_params()[0].adapter() {
                    CallableSourceParamAdapter::UnitValue if slots.is_empty() => "Unit{}",
                    CallableSourceParamAdapter::Identity if slots.len() == 1 => payload,
                    CallableSourceParamAdapter::RightNest if slots.len() > 1 => payload,
                    _ => {
                        unreachable!(
                            "the prepared existential projector continuation adapter agrees with \
                             its slots"
                        );
                    }
                };
                return Ok(format!(
                    "kioDeferredBodyValue({host}, {callee}).(func(any) any)({argument})"
                ));
            }
            _ => {
                unreachable!("a validated prepared existential continuation is callable");
            }
        }
    }
}

fn go_skin_invariant<T>(error: facade_skin::GoFacadeSkinError) -> T {
    unreachable!("prepared Go facade conversion violated its live-layout invariant: {error}")
}

/// One edge in the Go facade tree. Keeping the declaration role beside the
/// exact source component makes cross-kind collisions unrepresentable in the
/// tree and supplies the role tag used by the generated selector.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum ExportSelector {
    Module(String),
    Type(String),
}

impl ExportSelector {
    fn source(&self) -> &str {
        match self {
            Self::Module(source) | Self::Type(source) => source,
        }
    }
}

fn allocated_export_selector(
    parent: &[ExportSelector],
    selector: &ExportSelector,
    names: &crate::backends::return_names::ReturnNames,
) -> String {
    let owner = parent
        .iter()
        .filter_map(|segment| match segment {
            ExportSelector::Module(name) => Some(name.as_str()),
            ExportSelector::Type(_) => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    match selector {
        ExportSelector::Module(segment) => {
            let path = if owner.is_empty() {
                segment.clone()
            } else {
                format!("{owner}/{segment}")
            };
            names
                .module_path(&path)
                .pop()
                .expect("an exported module path has a final component")
        }
        ExportSelector::Type(name) => names.nominal(&owner, name).to_owned(),
    }
}

fn allocated_export_method<'a>(
    entry: &FacadeExportEntry,
    names: &'a crate::backends::return_names::ReturnNames,
) -> &'a str {
    let owner = entry.site.module_segments().join("/");
    match entry.site.owner() {
        BoundaryFacadeSiteOwner::ExportedFunction { name } => names.function(&owner, name),
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member } => {
            names.member(&owner, newtype, "ctor", member)
        }
        BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
            names.member(&owner, newtype, "projector", member)
        }
        BoundaryFacadeSiteOwner::HostFunction { .. } => {
            unreachable!("a host function does not own an export receiver method")
        }
    }
}
/// Every value group's param types, in declaration order — one inner
/// vec per group. The exported facade flattens these across groups
/// (`specs/backends/README.md` § Function-type FFI canonicalization)
/// while the internal body stays curried one layer per group.
fn value_group_param_types(sig: &crate::ast::Signature<Routed>) -> Vec<Vec<Option<Type<Routed>>>> {
    crate::backends::skin::erase_signature_value_groups(sig)
}

fn first_value_group_param_types(sig: &crate::ast::Signature<Routed>) -> Vec<Option<Type<Routed>>> {
    value_group_param_types(sig)
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// The Go method name on the package handle for a module function. Names
/// without source underscores retain the readable `mod_<module>_<leaf>`
/// spelling. An underscore in either source component selects the reserved
/// `mod_KioItem_<encoded-module>__<leaf>` class, keeping module separators
/// distinct from source underscores. Its internal capitals are outside the
/// readable class, and the encoded module contains no `__`, so the two source
/// components remain recoverable.
fn module_fn_method_name(module_key: &str, leaf: &str) -> String {
    if !module_key.contains('_') && !leaf.contains('_') {
        return format!("mod_{}_{leaf}", module_key.replace('/', "_"));
    }
    format!("mod_KioItem_{}__{leaf}", encode_item_module(module_key))
}

fn export_receiver_claim(
    path: &[ExportSelector],
) -> crate::backends::public_names::PublicNameClaim {
    let (modules, nominal) = match path.last() {
        Some(ExportSelector::Type(leaf)) => (&path[..path.len() - 1], Some(leaf.as_str())),
        Some(ExportSelector::Module(_)) => (path, None),
        None => unreachable!("the package root has its own handle"),
    };
    let module = modules
        .iter()
        .map(ExportSelector::source)
        .collect::<Vec<_>>()
        .join("/");
    super::history::receiver_type_claim(&module, nominal)
}

/// Render a Go `struct` body with gofmt-style field alignment: each
/// field's name is right-padded so the types line up in a column, a
/// single space separating the widest name from its type. `fields` is a
/// `(name, type)` list. Produces `type <name> struct {\n…\n}\n` with no
/// trailing blank line (the caller adds inter-item spacing).
pub(crate) fn render_go_struct(name: &str, fields: &[(String, String)]) -> String {
    let width = fields.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
    let mut out = format!("type {name} struct {{\n");
    for (fname, ftype) in fields {
        out.push_str(&format!("\t{fname:<width$} {ftype}\n"));
    }
    out.push_str("}\n");
    out
}

/// One Go function body's statement sink. The emitter writes control flow
/// directly into this block; expression-valued parents receive a fresh local
/// assigned by their child instead of an immediately-invoked closure.
#[derive(Default)]
struct GoBlock {
    source: String,
    indent: usize,
}

impl GoBlock {
    fn line(&mut self, source: impl AsRef<str>) {
        for line in source.as_ref().lines() {
            self.source.push_str(&"\t".repeat(self.indent));
            self.source.push_str(line);
            self.source.push('\n');
        }
    }

    fn open(&mut self, header: impl AsRef<str>) {
        self.line(format!("{} {{", header.as_ref()));
        self.indent += 1;
    }

    fn else_open(&mut self) {
        self.indent = self
            .indent
            .checked_sub(1)
            .expect("Go emitter block indentation underflow");
        self.line("} else {");
        self.indent += 1;
    }

    fn close(&mut self) {
        self.indent = self
            .indent
            .checked_sub(1)
            .expect("Go emitter block indentation underflow");
        self.line("}");
    }

    fn indent(&mut self) {
        self.indent += 1;
    }

    fn dedent(&mut self) {
        self.indent = self
            .indent
            .checked_sub(1)
            .expect("Go emitter block indentation underflow");
    }
}

impl GoStatementSink for GoBlock {
    fn line(&mut self, source: &str) {
        GoBlock::line(self, source);
    }

    fn open(&mut self, header: &str) {
        GoBlock::open(self, header);
    }

    fn indent(&mut self) {
        GoBlock::indent(self);
    }

    fn dedent(&mut self) {
        GoBlock::dedent(self);
    }

    fn close(&mut self) {
        GoBlock::close(self);
    }
}

#[derive(Clone, Copy)]
enum GoDestination<'a> {
    Return,
    Assign(&'a str),
    Discard,
}

impl GoDestination<'_> {
    fn write(self, out: &mut GoBlock, value: impl AsRef<str>) {
        match self {
            GoDestination::Return => out.line(format!("return {}", value.as_ref())),
            GoDestination::Assign(name) => out.line(format!("{name} = {}", value.as_ref())),
            GoDestination::Discard => out.line(format!("_ = {}", value.as_ref())),
        }
    }
}

fn render_go_closure(params: &[String], body: &GoBlock) -> String {
    let params = params
        .iter()
        .map(|name| format!("{name} any"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut source = format!("func({params}) any {{\n");
    source.push_str(&indent_go_source(&body.source));
    source.push('}');
    source
}

fn indent_go_source(source: &str) -> String {
    let mut indented = String::new();
    for line in source.lines() {
        indented.push('\t');
        indented.push_str(line);
        indented.push('\n');
    }
    indented
}

fn render_curried_closure(groups: &[Vec<String>], body: GoBlock) -> String {
    let mut groups = groups.iter().rev();
    let innermost = groups
        .next()
        .expect("Go emitter function has at least one runtime stage");
    let mut value = render_go_closure(innermost, &body);
    for group in groups {
        let mut wrapper = GoBlock::default();
        GoDestination::Return.write(&mut wrapper, format!("any({value})"));
        value = render_go_closure(group, &wrapper);
    }
    format!("any({value})")
}

/// Render every module fn in `entry` as a method on the package handle.
///
/// A module fn's first runtime stage becomes the Go method's parameters
/// (each value parameter is `any`; a type binder is a nullary method), and
/// the method returns `any`. Later stages are nested `func(...) any`
/// closures built innermost-outward. Every type binder occupies one hidden
/// nullary stage even though its type value is erased.
fn render_module_fns(
    module_key: &str,
    entry: &crate::pass::resolve::ModuleEntry<Routed>,
    roles: &HostRoleTable,
    package: &Package<Routed>,
    facades: &GoFacadeCatalog<'_>,
    names: &GoNames,
    host_methods: &super::history::HostMethods,
) -> Result<(String, super::facade::GoBodyRequirements), EmitError> {
    let selective_imports = build_selective_imports(&entry.module, package);
    let qualified_imports = build_qualified_imports(&entry.module.imports);
    let mut out = String::new();
    let mut requirements = super::facade::GoBodyRequirements::default();
    for item in &entry.module.items {
        if let crate::ast::Item::FnDef(f) = item {
            let method = module_fn_method_name(module_key, &f.name);
            let runtime_groups = runtime_param_name_groups(&f.sig);
            let mut emitter = BodyEmitter::new(
                package,
                roles,
                module_key,
                &selective_imports,
                &qualified_imports,
                facades,
                host_methods,
            );
            let emitted_groups = emitter.bind_param_groups(&runtime_groups);
            emitter.bind_type_params(&f.sig);
            let mut body = GoBlock::default();
            let body_value = emitter.emit_value(&f.body, &mut body)?;
            // A fn returning a closure literal whose binder-grouping
            // differs from its declared return function type's
            // product-grouping (`t() -> Boolc = (A & A) -> A` returning
            // `.[A](x, y)`) adapts the closure to the type's grouping.
            let body_value = emitter.adapt_fn_value_for_type(body_value, &f.body, &f.ret);
            requirements
                .merge(emitter.body_requirements)
                .unwrap_or_else(go_facade_invariant);
            body.line(format!("return {body_value}"));
            // The first runtime stage's params are the method's; the inner
            // stages curry as nested `func(...) any` closures. Go allows
            // unused params, so no guard is needed.
            let outer = emitted_groups.first().cloned().unwrap_or_default();
            let outer_list: String = outer
                .iter()
                .map(|name| format!("{name} any"))
                .collect::<Vec<_>>()
                .join(", ");
            let method_body = if emitted_groups.len() == 1 {
                indent_go_source(&body.source)
            } else {
                let closure = render_curried_closure(&emitted_groups[1..], body);
                format!("\treturn {closure}\n")
            };
            out.push_str(&format!(
                "func (pkg {}) {method}({outer_list}) any {{\n{method_body}}}\n\n",
                names.handle_ptr(&facades.host_binding_arguments()),
            ));
        }
    }
    Ok((out, requirements))
}

/// Collect a fn signature's value-parameter name groups (each callable
/// layer). Type-binder groups carry no runtime args and are dropped. An
/// empty signature yields one empty group (a nullary fn).
fn value_param_name_groups(sig: &crate::ast::Signature<Routed>) -> Vec<Vec<&str>> {
    let mut groups: Vec<Vec<&str>> = sig
        .canonical_groups()
        .into_iter()
        .filter_map(|group| match group {
            crate::ast::SignatureGroupRef::Value(params) => Some(
                params
                    .iter()
                    .filter_map(|p| match p {
                        crate::ast::SignatureParam::Value(vp) => Some(vp.name.as_str()),
                        crate::ast::SignatureParam::Type(_) => None,
                    })
                    .collect(),
            ),
            crate::ast::SignatureGroupRef::Type(_) => None,
        })
        .collect();
    if groups.is_empty() {
        groups.push(Vec::new());
    }
    groups
}

fn runtime_group_arities(sig: &crate::ast::Signature<Routed>) -> Vec<usize> {
    runtime_param_name_groups(sig)
        .into_iter()
        .map(|group| group.len())
        .collect()
}

fn underlying_fn_expr_sig(e: &Expr<Routed>) -> Option<&crate::ast::Signature<Routed>> {
    crate::backends::reconstruct::callback_signature(e, NominalValueRepresentation::Retained)
}

/// The value-arity of each value group of a fn signature, in order
/// (each callable layer's param count). A nullary fn yields `[0]`.
fn value_group_arities(sig: &crate::ast::Signature<Routed>) -> Vec<usize> {
    let arities: Vec<usize> = sig
        .canonical_groups()
        .into_iter()
        .filter_map(|group| match group {
            crate::ast::SignatureGroupRef::Value(params) => Some(
                params
                    .iter()
                    .filter(|p| matches!(p, crate::ast::SignatureParam::Value(_)))
                    .count(),
            ),
            crate::ast::SignatureGroupRef::Type(_) => None,
        })
        .collect();
    if arities.is_empty() { vec![0] } else { arities }
}

/// A use-imported surface name → the package-handle method name of the
/// module fn it resolves to (`mod_<from-key>_<leaf>`).
type SelectiveImports = BTreeMap<String, String>;

/// Alias → real module slash-path, from `import <pkg>/<mod> as a;` items,
/// so a qualified `a.fn(...)` callee resolves to the right module's
/// fn method. Mirrors Rust's `build_qualified_imports`.
type QualifiedImports = BTreeMap<String, String>;

fn build_qualified_imports(imports: &[crate::ast::Import]) -> QualifiedImports {
    let mut out = BTreeMap::new();
    for u in imports {
        if let crate::ast::ImportKind::Qualified { path, alias } = &u.kind {
            let path_str = path
                .segments
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("/");
            out.insert(alias.clone(), path_str);
        }
    }
    out
}

fn build_selective_imports(
    importer: &crate::ast::Module<Routed>,
    package: &Package<Routed>,
) -> SelectiveImports {
    crate::backends::selective_module_fn_import_owners(importer, package)
        .into_iter()
        .map(|(name, (owner, source))| {
            let method = module_fn_method_name(&owner, &source);
            (name, method)
        })
        .collect()
}

struct GoLocalBinding {
    source: String,
    emitted: String,
    ty: Option<Type<Routed>>,
}

/// Walks a module fn body and writes statement-oriented Go over the universal
/// erased value model (`any`). Every child computation is materialized before
/// the next child, preserving Kio's strict left-to-right effect order without
/// building nested call-once closures.
struct BodyEmitter<'a, 'p> {
    package: &'a Package<Routed>,
    /// Lexical type binders protect canonical resolution of annotated slots.
    type_params: Vec<crate::ast::TypeParam>,
    /// Kio source binding → unique Go local, in lexical scope order.
    locals: Vec<GoLocalBinding>,
    /// Per-function deterministic counter for bindings and temporary values.
    fresh: usize,
    /// Exact host-type identity → role for body literals and internal
    /// annotation-driven emission.
    roles: &'a HostRoleTable,
    /// The slash-path of the module whose fn body is being emitted —
    /// resolves a same-module call's bare name to its method.
    module_key: &'a str,
    /// Surface name → module-fn method name, for use-imported calls.
    selective_imports: &'a SelectiveImports,
    /// Alias → real module slash-path, for qualified `a.fn(...)` calls.
    qualified_imports: &'a QualifiedImports,
    /// Package-complete semantic facade realization. Host-call boundary
    /// semantics are looked up by structured site identity; raw expression
    /// signatures remain body-grouping metadata only.
    facades: &'a GoFacadeCatalog<'p>,
    host_methods: &'a super::history::HostMethods,
    body_requirements: super::facade::GoBodyRequirements,
}

impl GoFreshNames for BodyEmitter<'_, '_> {
    fn fresh(&mut self, class: &'static str) -> String {
        self.fresh_name(class)
    }

    fn host_expression(&self) -> &str {
        "pkg.host"
    }
}

impl<'a, 'p> BodyEmitter<'a, 'p> {
    fn new(
        package: &'a Package<Routed>,
        roles: &'a HostRoleTable,
        module_key: &'a str,
        selective_imports: &'a SelectiveImports,
        qualified_imports: &'a QualifiedImports,
        facades: &'a GoFacadeCatalog<'p>,
        host_methods: &'a super::history::HostMethods,
    ) -> Self {
        BodyEmitter {
            package,
            type_params: Vec::new(),
            locals: Vec::new(),
            fresh: 0,
            roles,
            module_key,
            selective_imports,
            qualified_imports,
            facades,
            host_methods,
            body_requirements: super::facade::GoBodyRequirements::default(),
        }
    }

    fn fresh_name(&mut self, class: &str) -> String {
        let index = self.fresh;
        self.fresh += 1;
        format!("__kio_{class}{index}")
    }

    fn bind_local(&mut self, source: &str) -> String {
        let index = self.fresh;
        self.fresh += 1;
        let emitted = format!("{}_{index}", go_local_ident(source));
        self.locals.push(GoLocalBinding {
            source: source.to_owned(),
            emitted: emitted.clone(),
            ty: None,
        });
        emitted
    }

    fn bind_param_groups(&mut self, groups: &[Vec<&str>]) -> Vec<Vec<String>> {
        groups
            .iter()
            .map(|group| group.iter().map(|name| self.bind_local(name)).collect())
            .collect()
    }

    fn bind_type_params(&mut self, signature: &crate::ast::Signature<Routed>) {
        self.type_params.extend(
            signature
                .params
                .iter()
                .filter_map(|parameter| match parameter {
                    crate::ast::SignatureParam::Type(parameter) => Some(parameter.clone()),
                    crate::ast::SignatureParam::Value(_) => None,
                }),
        );
    }

    fn canonical_type(&self, ty: &Type<Routed>) -> Type<Routed> {
        let module = &self
            .package
            .module(self.module_key)
            .expect("a routed Go body belongs to a package module")
            .module;
        crate::backends::boundary_facade::canonical_routed_type(
            self.package,
            module,
            &self.type_params,
            ty,
        )
    }

    fn nominal_identity(&self, ty: &Type<Routed>) -> QualifiedTypeName {
        let Type::Path { segments, .. } = self.canonical_type(ty) else {
            unreachable!("a resolved nominal operation names a nominal type")
        };
        let (name, module) = segments
            .split_last()
            .expect("a resolved nominal path is nonempty");
        QualifiedTypeName::new(
            module.iter().map(|segment| segment.name.clone()).collect(),
            name.name.clone(),
        )
        .expect("a resolved nominal operation has an exact module owner")
    }

    fn routed_value_type(&self, expr: &Expr<Routed>) -> Option<Type<Routed>> {
        let module = &self.package.module(self.module_key)?.module;
        let mut values = std::collections::HashMap::new();
        for binding in &self.locals {
            if let Some(ty) = &binding.ty {
                values.insert(binding.source.clone(), ty.clone());
            } else {
                values.remove(&binding.source);
            }
        }
        crate::backends::reconstruct::RoutedBodyTypes {
            package: self.package,
            module,
            type_params: &self.type_params,
            values: &values,
        }
        .value_type(expr)
    }

    fn local_name(&self, source: &str) -> String {
        self.locals
            .iter()
            .rev()
            .find(|binding| binding.source == source)
            .map(|binding| binding.emitted.clone())
            .unwrap_or_else(|| go_local_ident(source))
    }

    fn emit_value(
        &mut self,
        expression: &Expr<Routed>,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let value = self.fresh_name("v");
        out.line(format!("var {value} any"));
        self.emit_into(expression, GoDestination::Assign(&value), out)?;
        Ok(value)
    }

    /// Lower one Routed expression into an explicit result destination.
    fn emit_into(
        &mut self,
        e: &Expr<Routed>,
        destination: GoDestination<'_>,
        out: &mut GoBlock,
    ) -> Result<(), EmitError> {
        match e {
            crate::ast::Expr::BlockCall { ext, .. } => match *ext {},
            Expr::Unit { .. } => destination.write(out, "(Unit{})"),
            // Surface-only / pre-Routed variants: discharged via the
            // `Never`-witness `ext`. The surface-form removal guarantees
            // the pipeline substituted every one before structural
            // recovery.
            Expr::Path { ext, .. }
            | Expr::Call { ext, .. }
            | Expr::Tuple { ext, .. }
            | Expr::FnPlaceholder { ext, .. }
            | Expr::RecOrder { ext, .. }
            | Expr::RecQuote { ext, .. }
            | Expr::UserMacro { ext, .. }
            | Expr::ComptimeLiteral { ext, .. }
            | Expr::Ufcs { ext, .. }
            | Expr::OpChain { ext, .. }
            | Expr::RecCall { ext, .. } => match *ext {},
            Expr::StrLit { value, .. } => {
                destination.write(out, format!("any({})", go_string_lit(value)))
            }
            Expr::IntLit {
                digits, annotation, ..
            } => destination.write(
                out,
                format!("any({})", self.emit_int_lit(digits, annotation)?),
            ),
            Expr::FloatLit {
                digits, annotation, ..
            } => destination.write(
                out,
                format!("any({})", self.emit_float_lit(digits, annotation)?),
            ),
            Expr::BoolLit { value, .. } => destination.write(out, format!("any({value})")),
            Expr::Let {
                name, value, body, ..
            } => {
                let ty = self.routed_value_type(value);
                let ident = self.fresh_name("bind");
                out.line(format!("var {ident} any"));
                self.emit_into(value, GoDestination::Assign(&ident), out)?;
                out.line(format!("_ = {ident}"));
                self.locals.push(GoLocalBinding {
                    source: name.clone(),
                    emitted: ident,
                    ty,
                });
                self.emit_into(body, destination, out)?;
                self.locals.pop();
            }
            Expr::Seq { value, body, .. } => {
                self.emit_into(value, GoDestination::Discard, out)?;
                self.emit_into(body, destination, out)?;
            }
            Expr::LowHostCall { .. } => self.emit_low_host_call(e, destination, out)?,
            Expr::LowBoundRef { name, .. } => destination.write(out, self.local_name(name)),
            Expr::EnrichedConditional {
                cond,
                then_branch,
                else_branch,
                ..
            } => self.emit_conditional(cond, then_branch, else_branch, destination, out)?,
            Expr::EnrichedTuple {
                items, synth_ty, ..
            } => {
                let value = self.emit_tuple_typed(items, synth_ty, out)?;
                destination.write(out, value);
            }
            Expr::EnrichedProject {
                target,
                index,
                arity,
                ..
            } => {
                let value = self.emit_project(target, *index, *arity, out)?;
                destination.write(out, value);
            }
            Expr::EnrichedInject {
                payload,
                variant,
                variants,
                ..
            } => {
                let value = self.emit_inject(payload, *variant, *variants, out)?;
                destination.write(out, value);
            }
            Expr::EnrichedMatch {
                scrutinee, arms, ..
            } => self.emit_match(scrutinee, arms, destination, out)?,
            Expr::EnrichedFieldGet {
                target,
                index,
                arity,
                target_ty,
                ..
            } => {
                let value = self.emit_project(target, *index, *arity, out)?;
                let target_type = self.canonical_type(target_ty);
                let slot = crate::backends::reconstruct::nth_product_slot_ty_for_arity(
                    &target_type,
                    *index,
                    *arity,
                )
                .expect("a routed field projection fits its resolved product arity");
                let nominal = self.nominal_identity(slot);
                destination.write(
                    out,
                    self.facades.project_nominal(&nominal, &value, "pkg.host"),
                );
            }
            Expr::LowModuleCall {
                mangled,
                type_args,
                args,
                sig,
                ret_ty,
                ..
            } => {
                let value =
                    self.emit_module_call(mangled, type_args, args, sig, ret_ty.as_ref(), out)?;
                destination.write(out, value);
            }
            Expr::LowQualifiedModuleCall {
                mangled,
                type_args,
                args,
                sig,
                ret_ty,
                ..
            } => {
                let value = self.emit_qualified_module_call(
                    mangled,
                    type_args,
                    args,
                    sig,
                    ret_ty.as_ref(),
                    out,
                )?;
                destination.write(out, value);
            }
            Expr::LowNewtypeCtor {
                newtype,
                member,
                type_args,
                payload,
                ..
            } => {
                let value =
                    self.emit_newtype_member(None, newtype, member, type_args, payload, out)?;
                destination.write(out, value);
            }
            Expr::LowNewtypeProj {
                newtype,
                member,
                type_args,
                target,
                ..
            } => {
                let value =
                    self.emit_newtype_member(None, newtype, member, type_args, target, out)?;
                destination.write(out, value);
            }
            Expr::LowAbsurdCall { value_arg, .. } => {
                // A bottom elimination can itself feed a binding, return or
                // argument. Keep it in the ordinary expression position so
                // the caller never emits a statement after a bare panic.
                let value = self.emit_value(value_arg, out)?;
                destination.write(out, format!("kioAbsurd({value})"));
            }
            Expr::FnExpr { sig, body, .. } => {
                let ty = self.routed_value_type(e);
                let value = self.emit_fn_expr(sig, body)?;
                let value = self.mark_generic_arrow(ty.as_ref(), &value)?;
                destination.write(out, value);
            }
            Expr::LowClosureCall {
                name,
                type_args,
                args,
                ..
            } => {
                // A call to a captured closure bound to local `name`. In
                // the uniform body the closure is a Go `func(...any) any`,
                // so apply it directly. The closure was emitted curried
                // per value-group; a saturated call applies one group.
                let callee =
                    self.emit_resolved_type_applications(self.local_name(name), type_args, out);
                let callee_type = self
                    .locals
                    .iter()
                    .rev()
                    .find(|binding| binding.source == *name)
                    .and_then(|binding| binding.ty.clone());
                let callee = if let (Some(ty), [type_arg]) = (callee_type, type_args.as_slice()) {
                    self.adapt_selected_stage_type(&ty, type_arg, &callee)?
                } else {
                    callee
                };
                let value = self.emit_apply(&callee, args, out)?;
                destination.write(out, value);
            }
            Expr::LowIndirectCall {
                callee,
                type_args,
                args,
                ..
            } => {
                let c = self.emit_value(callee, out)?;
                let c = self.emit_resolved_type_applications(c, type_args, out);
                let c = if let [type_arg] = type_args.as_slice() {
                    self.adapt_selected_stage(callee, type_arg, &c)?
                } else {
                    c
                };
                // The callee expression is `any`; assert it to the Go
                // closure type for the arg count before applying. When the
                // callee is a closure literal, its declared param types are
                // in hand, so adapt each fn-valued arg to its slot's
                // grouping (a flat fn value re-grouped into the product
                // domain an abi-arity-1 slot expects — e.g. a 2-param host
                // fn flowing into a `(A & B) -> C` parameter). Other callee
                // forms carry no param types here; their args pass through.
                match callee.as_ref() {
                    Expr::FnExpr { sig, .. } => {
                        let param_tys = first_value_group_param_types(sig);
                        let value = self.emit_apply_adapting(&c, args, &param_tys, out)?;
                        destination.write(out, value);
                    }
                    _ => {
                        let value = self.emit_apply_erased(&c, args, out)?;
                        destination.write(out, value);
                    }
                }
            }
            Expr::LowTypeApplication {
                callee, type_arg, ..
            } => {
                let c = self.emit_value(callee, out)?;
                let value =
                    self.emit_resolved_type_applications(c, std::slice::from_ref(type_arg), out);
                let value = self.adapt_selected_stage(callee, type_arg, &value)?;
                destination.write(out, value);
            }
            Expr::LowCpsProjectorApply {
                newtype,
                module_path,
                receiver,
                continuation,
                continuation_ty,
                ..
            } => {
                let nominal = QualifiedTypeName::new(
                    module_path.split('/').map(str::to_owned).collect(),
                    newtype,
                )
                .expect("a routed CPS projector has an exact nominal owner");
                let value = self.emit_cps_projector_apply(
                    &nominal,
                    receiver,
                    continuation,
                    continuation_ty,
                    out,
                )?;
                destination.write(out, value);
            }
            Expr::LowHostFnValueRef {
                name, module_path, ..
            } => {
                let value = self.emit_host_fn_value_ref(name, module_path)?;
                destination.write(out, value);
            }
            Expr::LowModuleFnValueRef { mangled, sig, .. } => {
                let value = self.emit_module_fn_value_ref(mangled, sig)?;
                destination.write(out, value);
            }
            Expr::LowQualifiedNewtypeMember {
                module_path,
                newtype,
                member,
                type_args,
                payload,
                ..
            } => {
                let value = self.emit_newtype_member(
                    Some(module_path),
                    newtype,
                    member,
                    type_args,
                    payload,
                    out,
                )?;
                destination.write(out, value);
            }
        }
        Ok(())
    }

    fn emit_newtype_member(
        &mut self,
        module: Option<&str>,
        name: &str,
        member: &str,
        type_args: &[Type<Routed>],
        payload: &Expr<Routed>,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let mut segments = module
            .map(|module| module.split('/').map(str::to_owned).collect::<Vec<_>>())
            .unwrap_or_default();
        segments.push(name.to_owned());
        let nominal =
            self.nominal_identity(&Type::synth_path(segments, Vec::new(), payload.span()));
        let Some(crate::backends::value_plan::ValueNominalDeclaration::Newtype(declaration)) =
            crate::backends::value_plan::nominal_declaration(self.package, &nominal)
        else {
            unreachable!("a resolved Go newtype member retains its declaration")
        };
        let value = self.emit_value(payload, out)?;
        if member == declaration.constructor.name {
            let substitution = declaration
                .type_params
                .iter()
                .chain(&declaration.existential_params)
                .zip(type_args)
                .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
                .collect();
            let payload_type =
                crate::backends::reconstruct::apply_subst(&declaration.payload, &substitution);
            let value = self.adapt_fn_value_for_type(value, payload, &payload_type);
            Ok(self.facades.construct_nominal(&nominal, &value))
        } else {
            assert_eq!(
                member, declaration.projector.name,
                "a resolved Go newtype member is its constructor or projector"
            );
            let value = format!("kioDeferredBodyValue(pkg.host, {value})");
            Ok(self.facades.project_nominal(&nominal, &value, "pkg.host"))
        }
    }

    /// Project exactly the resolved nominal envelope before applying the
    /// existential continuation's erased type stages and value ABI.
    fn emit_cps_projector_apply(
        &mut self,
        nominal: &QualifiedTypeName,
        receiver: &Expr<Routed>,
        continuation: &Expr<Routed>,
        continuation_ty: &Type<Routed>,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let receiver_value = self.emit_value(receiver, out)?;
        let receiver_name = self.fresh_name("cps_receiver");
        out.line(format!("var {receiver_name} any"));
        out.line(format!(
            "{receiver_name} = {}",
            self.facades
                .project_nominal(nominal, &receiver_value, "pkg.host")
        ));

        let continuation_value = self.emit_value(continuation, out)?;
        let continuation_name = self.fresh_name("cps_continuation");
        out.line(format!("var {continuation_name} any"));
        out.line(format!("{continuation_name} = {continuation_value}"));

        let (type_stages, callable) = continuation_ty.peel_leading_foralls();
        let Type::Function { abi_arity, .. } = callable else {
            unreachable!("a routed CPS projector continuation has a function type")
        };
        assert!(
            *abi_arity <= 1,
            "a routed CPS projector continuation has zero or one ABI slot"
        );
        let continuation_name =
            self.emit_erased_type_applications(continuation_name, type_stages, out);
        let arguments = [receiver_name];
        Ok(go_apply_body(&continuation_name, &arguments[..*abi_arity]))
    }

    /// `LowHostFnValueRef { name, module_path, .. }` → a Go closure that
    /// forwards through the host record with the same FFI conversion as a
    /// direct host call. Its internal closure shape retains every prepared
    /// runtime stage: one nullary layer per type binder and one layer per
    /// value group. The deepest layer converts all accumulated value params,
    /// invokes the value-only host ABI, and converts the return into the
    /// internal representation.
    ///
    /// The closure's natural rep is **flat** — one parameter per value
    /// param, matching a same-arity call. When the value flows into a slot
    /// whose function type groups those params differently (a product
    /// domain, abi-arity 1), the flow site re-groups it via
    /// [`Self::adapt_fn_value_for_type`] — keeping host- and module-fn
    /// value-refs on the same flat convention.
    fn emit_host_fn_value_ref(
        &mut self,
        name: &str,
        module_path: &str,
    ) -> Result<String, EmitError> {
        let catalog = self.facades;
        let site_id = host_site_id(module_path, name);
        let site = catalog.site(&site_id).unwrap_or_else(|| {
            unreachable!(
                "the Routed host-function value `{module_path}.{name}` must have a prepared live \
                 facade site"
            )
        });
        let live = site.live().unwrap_or_else(|| {
            unreachable!("a Routed host-function value cannot select a retained facade site")
        });
        let entry = live.callable_entry().unwrap_or_else(go_facade_invariant);
        let mut groups = Vec::with_capacity(entry.stages().len());
        let mut value_stages = Vec::new();
        for stage in entry.stages() {
            if let Some(type_stage) = stage.type_stage() {
                type_stage.require_invoke_nullary();
                groups.push(Vec::new());
                continue;
            }
            let value = stage.value_stage().unwrap_or_else(|| {
                unreachable!("every prepared host callable head is either type- or value-valued")
            });
            let source_groups = value.source_groups().unwrap_or_else(go_facade_invariant);
            let params = (0..source_groups.len())
                .map(|_| self.fresh_name("host_value_arg"))
                .collect::<Vec<_>>();
            groups.push(params);
            value_stages.push((value, source_groups));
        }
        if groups.is_empty() {
            unreachable!("a prepared host callable has at least one runtime stage");
        }

        let slots = entry
            .stages()
            .iter()
            .filter_map(GoLiveHeadStage::value_stage)
            .flat_map(|stage| {
                stage
                    .public_parameters()
                    .unwrap_or_else(go_facade_invariant)
            })
            .collect::<Vec<_>>();
        let returned_type = entry
            .returned()
            .boundary_type()
            .unwrap_or_else(go_facade_invariant);
        let returned_is_unit = matches!(
            entry.returned().view().unwrap_or_else(go_facade_invariant),
            super::facade::GoLiveFacadeUseView::Unit
        );
        let signature = format!(
            "func({}){}",
            slots
                .iter()
                .map(|slot| { slot.boundary_type().unwrap_or_else(go_facade_invariant) })
                .collect::<Vec<_>>()
                .iter()
                .map(|ty| ty.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            if returned_is_unit {
                String::new()
            } else {
                format!(" {returned_type}")
            }
        );

        let mut body = GoBlock::default();
        let callee = self.fresh_name("host_value_callee");
        body.line(format!("var {callee} {signature}"));
        body.line(format!(
            "{callee} = pkg.host.{}",
            self.host_methods.get(module_path, name)
        ));
        let mut public_arguments = Vec::with_capacity(slots.len());
        let mut value_index = 0usize;
        for (stage_index, stage) in entry.stages().iter().enumerate() {
            let Some(value) = stage.value_stage() else {
                continue;
            };
            let params = &groups[stage_index];
            public_arguments.extend(self.expand_host_value_stage(
                value,
                &value_stages[value_index].1,
                params,
                &mut body,
            )?);
            value_index += 1;
        }
        if public_arguments.len() != slots.len() {
            unreachable!(
                "the prepared host callable source groups expand to its exact public slot \
                 inventory"
            );
        }
        let call = format!("{callee}({})", public_arguments.join(", "));
        if returned_is_unit {
            body.line(call);
            body.line("return Unit{}");
        } else {
            let returned =
                facade_skin::convert(entry.returned(), &call, FfiDir::In, &mut body, self)
                    .unwrap_or_else(go_skin_invariant);
            body.line(format!("return {returned}"));
        }
        Ok(render_curried_closure(&groups, body))
    }

    fn expand_host_value_stage(
        &mut self,
        stage: &GoLiveValueHeadStage<'_, '_>,
        source_groups: &[super::facade::GoLiveValueSourceGroup<'_, '_, '_>],
        body_arguments: &[String],
        out: &mut GoBlock,
    ) -> Result<Vec<String>, EmitError> {
        if source_groups.len() != body_arguments.len() {
            unreachable!(
                "a prepared host value stage has one body parameter per prepared source group"
            );
        }
        let mut public = Vec::with_capacity(stage.slots().len());
        for (source, body_argument) in source_groups.iter().zip(body_arguments) {
            match source.view() {
                GoLiveValueSourceGroupView::UnitValue => {}
                GoLiveValueSourceGroupView::Identity(slot) => public.push(
                    facade_skin::convert(slot, body_argument, FfiDir::Out, out, self)
                        .unwrap_or_else(go_skin_invariant),
                ),
                GoLiveValueSourceGroupView::RightNest(slots) => {
                    let expanded = self.fresh_name("host_value_slots");
                    out.line(format!(
                        "{expanded} := kioProductSlots(pkg.host, {body_argument}, {})",
                        slots.len()
                    ));
                    for (index, slot) in slots.iter().enumerate() {
                        public.push(
                            facade_skin::convert(
                                slot,
                                &format!("{expanded}[{index}]"),
                                FfiDir::Out,
                                out,
                                self,
                            )
                            .unwrap_or_else(go_skin_invariant),
                        );
                    }
                }
            }
        }
        Ok(facade_skin::group_public_arguments(
            &stage
                .public_parameters()
                .unwrap_or_else(go_facade_invariant),
            &public,
        )
        .unwrap_or_else(go_skin_invariant))
    }

    /// `LowModuleFnValueRef { mangled, sig }` → a Go closure forwarding to
    /// the resolved package-handle module-fn method. The closure's params and
    /// result are all the internal erased `any` (a module-fn method is
    /// `any`-typed throughout), so no conversion is needed — only the
    /// arity is reproduced. Cross-module imports resolve the method name.
    fn emit_module_fn_value_ref(
        &mut self,
        mangled: &str,
        sig: &crate::ast::Signature<Routed>,
    ) -> Result<String, EmitError> {
        let method = match self.selective_imports.get(mangled) {
            Some(m) => m.clone(),
            None => module_fn_method_name(self.module_key, mangled),
        };
        // The package-handle method binds the fn's **first** runtime stage and
        // returns nested `func(...) any` closures for the inner stages
        // (see `render_module_fns`). So the value-ref closure binds only
        // the first group's params and forwards them to `pkg.method(...)`;
        // the method's own currying supplies the inner-group layers, which
        // a per-group application (`get()(x)(y)`) reaches through the
        // erased-call assertions (`.(func(any) any)(…)`). Binding *every*
        // group's params in one flat closure and passing them all to
        // `pkg.method` is wrong on two counts — the method takes only the
        // first group, and the flat closure can't be applied one group at
        // a time — so a multi-group module-fn value failed at runtime.
        let first_group = runtime_group_arities(sig).first().copied().unwrap_or(0);
        let params: Vec<String> = (0..first_group).map(|_| self.fresh_name("arg")).collect();
        let mut body = GoBlock::default();
        body.line(format!("return pkg.{method}({})", params.join(", ")));
        Ok(format!("any({})", render_go_closure(&params, &body)))
    }

    /// Lower a Kio closure `.(x, y) { body }` to a Go closure.
    ///
    /// A value group with `n ≥ 2` binders **destructures a single product
    /// param** (Kio's multi-binder-in-one-group semantics: the binders
    /// name the slots of one `(A & B & …)` argument). The function type
    /// such a closure inhabits has `abi_arity 1` (one product param), and
    /// every *call* through that type passes one product `[]any` (see
    /// `emit_apply_erased`, which asserts `func(any) any` for an
    /// abi-arity-1 type). So the closure takes one `any` product param and
    /// peels each binder from it. A 0- or 1-binder group takes its binders
    /// directly. Multiple value groups curry (each group its own closure
    /// layer). The closure value is boxed to `any`.
    fn emit_fn_expr(
        &mut self,
        sig: &crate::ast::Signature<Routed>,
        body: &Expr<Routed>,
    ) -> Result<String, EmitError> {
        let groups = runtime_param_name_groups(sig);
        let saved_locals = self.locals.len();
        let saved_types = self.type_params.len();
        self.bind_type_params(sig);
        let emitted_groups = self.bind_param_groups(&groups);
        let mut closure_body = GoBlock::default();
        let body_value = self.emit_value(body, &mut closure_body);
        self.locals.truncate(saved_locals);
        self.type_params.truncate(saved_types);
        let body_value = body_value?;
        closure_body.line(format!("return {body_value}"));
        // Each value group renders one closure layer taking its binders as
        // separate params; multiple groups curry. Whether a single
        // `n >= 2`-binder group actually destructures one product param
        // (Kio's `.[A](x, y) : (A & A) -> A`) or is a genuine n-argument
        // layer (`.[A][B](s, m) : (A) -> B -> …`) is *not* decidable from
        // the binders — only from the function type the closure inhabits.
        // So the literal stays multi-param, and a flow site that knows the
        // expected type adapts it (see `adapt_fn_value_for_type`).
        Ok(render_curried_closure(&emitted_groups, closure_body))
    }

    /// Adapt a fn-valued expression `rendered` (whose source is `source`)
    /// to the **product-grouping** the function type `expected` requires,
    /// when the two differ.
    ///
    /// A Kio closure's binders are grouped one way (each value group's
    /// binders), but the function type it flows into groups its
    /// parameters another way (its `abi_arity` product params). When a
    /// group's binder count differs from the type's first-group product
    /// arity, the closure must be wrapped so a call through the typed slot
    /// (which passes the type's grouping) reaches the closure's grouping.
    ///
    /// Concretely: a closure `.[A](x, y)` (one 2-binder group) flowing
    /// into `(A & A) -> A` (abi_arity 1, one product param) is wrapped
    /// `func(__a0 any) any { return inner(__a0[0], __a0[1]) }`; a closure
    /// already matching the type's grouping is returned unchanged. Only a
    /// `FnExpr` source with a known group structure is adapted; any other
    /// fn value passes through (its grouping already matches its type).
    fn adapt_fn_value_for_type(
        &self,
        rendered: String,
        source: &Expr<Routed>,
        expected: &Type<Routed>,
    ) -> String {
        let Some(sig) = underlying_fn_expr_sig(source) else {
            return rendered;
        };
        let expected = peel_forall(expected);
        let Type::Function {
            param, abi_arity, ..
        } = expected
        else {
            return rendered;
        };
        let groups = value_param_name_groups(sig);
        // The closure's outermost group binder count vs. the type's first
        // product-param arity. Only the common single-group case is
        // adapted; a multi-group (curried) closure already lines its
        // groups up with the type's curried params.
        let Some(first_group) = groups.first() else {
            return rendered;
        };
        let binder_count = first_group.len();
        let type_arity = Type::right_spine_take(param, *abi_arity).len();
        if binder_count == type_arity || groups.len() > 1 {
            return rendered;
        }
        // Mismatch: the closure groups its binders as `binder_count`
        // separate params, the type passes `type_arity` product slots.
        // The church case is `binder_count > type_arity` (n binders, 1
        // product): wrap so one product arg is peeled into n binder args.
        if type_arity == 1 && binder_count >= 2 {
            let peels: Vec<String> = (0..binder_count)
                .map(|i| product_param_slot_access("__a0", i, binder_count))
                .collect();
            let call = go_apply_body(&rendered, &peels);
            return format!("any(func(__a0 any) any {{ return {call} }})");
        }
        rendered
    }

    /// Apply resolved type arguments without combining their observable stages.
    fn emit_resolved_type_applications(
        &mut self,
        callee: String,
        type_args: &[Type<Routed>],
        out: &mut GoBlock,
    ) -> String {
        self.emit_erased_type_applications(callee, type_args.len(), out)
    }

    fn mark_generic_arrow(
        &self,
        ty: Option<&Type<Routed>>,
        value: &str,
    ) -> Result<String, EmitError> {
        let Some(ty) = ty else {
            return Ok(value.to_owned());
        };
        let mut free = std::collections::HashSet::new();
        crate::pass::typecheck_core::collect_free_type_vars(ty, &mut free);
        if !self
            .type_params
            .iter()
            .any(|binder| free.contains(&binder.name))
        {
            return Ok(value.to_owned());
        }
        let module = &self
            .package
            .module(self.module_key)
            .expect("a routed Go body belongs to a package module")
            .module;
        let body = crate::backends::boundary_facade::prepare_body_facade(
            self.package,
            module,
            &self.type_params,
            ty,
            self.facades.prepared_sites(),
            self.facades.semantic_nominals(),
        )
        .unwrap_or_else(|error| unreachable!("resolved Go arrow facade planning failed: {error}"));
        let site = self
            .facades
            .body_site(&body)
            .unwrap_or_else(go_facade_invariant);
        let root = site.body_root().unwrap_or_else(go_facade_invariant);
        let GoLiveFacadeUseView::Function {
            semantic,
            layout,
            slots,
            result,
        } = root.view().unwrap_or_else(go_facade_invariant)
        else {
            return Ok(value.to_owned());
        };
        if result.bound_binder().is_none() {
            return Ok(value.to_owned());
        }
        match layout.body_abi_arity() {
            0 if slots
                .iter()
                .all(|slot| matches!(slot.view(), Ok(GoLiveFacadeUseView::Unit))) =>
            {
                Ok(format!("kioMarkArrow0(({value}).(func() any))"))
            }
            1 if slots.len() == 1 && slots[0].bound_binder().is_some() => {
                Ok(format!("kioMarkArrow1(({value}).(func(any) any))"))
            }
            _ => Ok(
                facade_skin::deferred_bound_arrow(&semantic, &slots, &result, layout, value)
                    .unwrap_or_else(go_skin_invariant)
                    .unwrap_or_else(|| value.to_owned()),
            ),
        }
    }

    fn adapt_selected_stage(
        &mut self,
        callee: &Expr<Routed>,
        type_arg: &Type<Routed>,
        selected: &str,
    ) -> Result<String, EmitError> {
        let Some(ty) = self.routed_value_type(callee) else {
            return Ok(selected.to_owned());
        };
        self.adapt_selected_stage_type(&ty, type_arg, selected)
    }

    fn adapt_selected_stage_type(
        &mut self,
        ty: &Type<Routed>,
        type_arg: &Type<Routed>,
        selected: &str,
    ) -> Result<String, EmitError> {
        let Type::Forall {
            param: binder,
            body,
            ..
        } = ty
        else {
            return Ok(selected.to_owned());
        };
        let Type::Function {
            param,
            abi_arity: 1,
            ..
        } = body.as_ref()
        else {
            return Ok(selected.to_owned());
        };
        let Type::Path { segments, args, .. } = param.as_ref() else {
            return Ok(selected.to_owned());
        };
        if segments.len() != 1 || segments[0].name != binder.name || !args.is_empty() {
            return Ok(selected.to_owned());
        }
        let stage_body = body.as_ref();
        let module = &self
            .package
            .module(self.module_key)
            .expect("a routed Go body belongs to a package module")
            .module;
        let body = crate::backends::boundary_facade::prepare_body_facade(
            self.package,
            module,
            &self.type_params,
            type_arg,
            self.facades.prepared_sites(),
            self.facades.semantic_nominals(),
        )
        .unwrap_or_else(|error| unreachable!("resolved Go body facade planning failed: {error}"));
        let site = self
            .facades
            .body_site(&body)
            .unwrap_or_else(go_facade_invariant);
        let root = site.body_root().unwrap_or_else(go_facade_invariant);
        if matches!(
            root.view().unwrap_or_else(go_facade_invariant),
            GoLiveFacadeUseView::Erased { .. } | GoLiveFacadeUseView::Bottom
        ) {
            return Ok(selected.to_owned());
        }
        self.body_requirements
            .record(&site)
            .unwrap_or_else(go_facade_invariant);
        let mut conversion = GoBlock::default();
        let mut names = FacadeFreshNames::new(format!(
            "host.(Host{})",
            self.facades.host_binding_arguments()
        ));
        let converted =
            facade_skin::convert(&root, "value", FfiDir::Out, &mut conversion, &mut names)
                .unwrap_or_else(go_skin_invariant);
        conversion.line(format!("return {converted}"));
        let converter = format!(
            "func(host any, value any) any {{\n{}}}",
            indent_go_source(&conversion.source)
        );
        let mut remaining = stage_body;
        let mut stages = 0usize;
        while let Type::Function {
            param,
            ret,
            abi_arity: 1,
            ..
        } = remaining
        {
            let Type::Path { segments, args, .. } = param.as_ref() else {
                break;
            };
            if segments.len() != 1 || segments[0].name != binder.name || !args.is_empty() {
                break;
            }
            stages += 1;
            remaining = ret;
        }
        let mut wrapped = String::new();
        for stage in 0..stages {
            let target = if stage == 0 { selected } else { "stage_result" };
            wrapped.push_str(&format!("any(func(argument any) any {{ argument = kioAttachDeferredNative(argument, {converter}); "));
            let call = go_apply_body(target, &["argument".to_owned()]);
            if stage + 1 == stages {
                wrapped.push_str(&format!("return {call}"));
            } else {
                wrapped.push_str(&format!("stage_result := {call}; return "));
            }
        }
        for _ in 0..stages {
            wrapped.push_str(" })");
        }
        Ok(wrapped)
    }

    /// Apply `count` erased type arguments to an internal closure. Each
    /// application asserts the current `any` result to a nullary closure and
    /// invokes it, preserving one observable call boundary per type binder.
    fn emit_erased_type_applications(
        &mut self,
        mut callee: String,
        count: usize,
        out: &mut GoBlock,
    ) -> String {
        for _ in 0..count {
            let applied = self.fresh_name("type_stage");
            out.line(format!("var {applied} any"));
            let call = go_apply_body(&callee, &[]);
            out.line(format!("{applied} = {call}"));
            callee = applied;
        }
        callee
    }

    /// Apply a closure named by Go expression `callee` (already a Go
    /// `func` value-or-`any`) to `args`. The callee may be an `any`-typed
    /// local; assert it to the arity-matched Go func type first.
    fn emit_apply(
        &mut self,
        callee: &str,
        args: &[Expr<Routed>],
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        self.emit_apply_erased(callee, args, out)
    }

    /// Apply an `any`-typed callee expression to `args` by asserting it to
    /// the arity-matched Go closure type `func(any, …) any` and calling.
    fn emit_apply_erased(
        &mut self,
        callee: &str,
        args: &[Expr<Routed>],
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        self.emit_apply_adapting(callee, args, &[], out)
    }

    /// Like [`Self::emit_apply_erased`], but adapts each fn-valued arg to
    /// the callee's declared param type when known (`param_tys[i]`). A
    /// flat fn value (a closure literal, a host- / module-fn value-ref)
    /// flowing into a slot whose function type groups its parameters as a
    /// product domain (abi-arity 1) is re-grouped by
    /// [`Self::adapt_fn_value_for_type`] — the same bridge applied at
    /// fn-return sites, here at the call-argument flow site. A missing /
    /// non-function `param_tys[i]` leaves the arg unchanged (the adapt is
    /// a no-op), so passing `&[]` recovers the unadapted apply.
    fn emit_apply_adapting(
        &mut self,
        callee: &str,
        args: &[Expr<Routed>],
        param_tys: &[Option<Type<Routed>>],
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let slots = whole_product_argument(args)
            .map(|source| self.emit_value(source, out))
            .transpose()?
            .map(|source| {
                let slots = self.fresh_name("slots");
                out.line(format!(
                    "{slots} := kioProductSlots(pkg.host, {source}, {})",
                    args.len()
                ));
                slots
            });
        let mut emitted = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let rendered = match &slots {
                Some(slots) => format!("{slots}[{i}]"),
                None => self.emit_value(a, out)?,
            };
            let rendered = match param_tys.get(i).and_then(|t| t.as_ref()) {
                Some(ty) => self.adapt_fn_value_for_type(rendered, a, ty),
                None => rendered,
            };
            emitted.push(rendered);
        }
        Ok(go_apply_body(callee, &emitted))
    }

    /// A qualified module call (`import <pkg>/<mod> as a; a.fn(...)`): the
    /// `mangled` is the `<module-key>.<leaf>` qualified form. Resolve the
    /// `.`-joined head to a module key and the leaf to its method.
    fn emit_qualified_module_call(
        &mut self,
        mangled: &str,
        type_args: &[Type<Routed>],
        args: &[Expr<Routed>],
        sig: &crate::ast::Signature<Routed>,
        ret_ty: Option<&Type<Routed>>,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        // `mangled` is `<alias>.<leaf>` (the alias is a single segment
        // from `import <pkg>/<mod> as <alias>;`). Resolve the alias to its
        // real module slash-path, then build the module-fn method name.
        let (alias, leaf) = mangled.split_once('.').ok_or_else(|| {
            EmitError::unsupported(format!(
                "Go emitter: qualified module call `{mangled}` is not `<alias>.<leaf>`"
            ))
        })?;
        let module_key = self.qualified_imports.get(alias).ok_or_else(|| {
            EmitError::unsupported(format!(
                "Go emitter: qualified-call alias `{alias}` has no `import … as {alias};` mapping"
            ))
        })?;
        let method = module_fn_method_name(module_key, leaf);
        let semantic = ret_ty.and_then(|ret| {
            crate::backends::reconstruct::module_function_scheme(
                self.package,
                module_key,
                leaf,
                ret.span(),
            )
        });
        self.emit_grouped_method_call(&method, type_args, args, sig, semantic.as_ref(), out)
    }

    /// Emit a call to a package-handle module-fn method `method` over `args`,
    /// honoring currying: the method binds the fn's **first** value group
    /// and returns nested closures for inner groups; args spanning further
    /// groups are applied to the returned closure group by group. A call
    /// supplying *fewer* args than the first group is a value-leaving
    /// partial: the call is wrapped in a closure that binds the missing
    /// first-group slots. Shared by [`Self::emit_module_call`] and
    /// [`Self::emit_qualified_module_call`].
    fn emit_grouped_method_call(
        &mut self,
        method: &str,
        type_args: &[Type<Routed>],
        args: &[Expr<Routed>],
        sig: &crate::ast::Signature<Routed>,
        semantic: Option<&Type<Routed>>,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let group_arities = value_group_arities(sig);
        let first = group_arities.first().copied().unwrap_or(0);
        let staged_callee = if !type_args.is_empty() {
            let first_stage = self.fresh_name("type_stage");
            out.line(format!("var {first_stage} any"));
            out.line(format!("{first_stage} = pkg.{method}()"));
            let selected = self.emit_resolved_type_applications(first_stage, &type_args[1..], out);
            let selected = if let ([type_arg], Some(semantic)) = (type_args, semantic) {
                self.adapt_selected_stage_type(semantic, type_arg, &selected)?
            } else {
                selected
            };
            Some(selected)
        } else {
            None
        };
        // Each value arg, adapted to its declared param slot's grouping
        // when the slot is a function type and the arg is a fn value
        // whose binder grouping differs (a host-fn value of N args
        // flowing into a `(N-slot product) -> R` slot).
        let param_tys = sig_all_value_param_types(sig);
        let mut emitted = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let v = self.emit_value(a, out)?;
            let v = match param_tys.get(i).and_then(|t| t.as_ref()) {
                Some(t) => self.adapt_fn_value_for_type(v, a, t),
                None => v,
            };
            emitted.push(v);
        }
        // A direct call carries leading type applications on this node. The
        // method itself is the first nullary type stage; further binders are
        // nullary closures returned from it. Value applications then begin at
        // the first value group.
        if !type_args.is_empty() {
            let mut call = staged_callee.expect("type applications produced a staged callee");
            if !sig.has_value_group() {
                assert!(
                    args.is_empty(),
                    "a routed type-only head has no value arguments"
                );
                return Ok(call);
            }
            if args.len() < first {
                let missing = first - args.len();
                let fresh: Vec<String> = (0..missing).map(|_| self.fresh_name("partial")).collect();
                let mut all_args = emitted.clone();
                all_args.extend(fresh.iter().cloned());
                let mut body = GoBlock::default();
                body.line(format!("return {}", go_apply_body(&call, &all_args)));
                return Ok(format!("any({})", render_go_closure(&fresh, &body)));
            }
            call = go_apply_body(&call, &emitted[..first]);
            let mut consumed = first;
            for arity in group_arities.iter().skip(1) {
                if consumed >= emitted.len() {
                    break;
                }
                let slice = &emitted[consumed..(consumed + arity).min(emitted.len())];
                call = go_apply_body(&call, slice);
                consumed += arity;
            }
            return Ok(call);
        }

        // Value-leaving partial: fewer args than the method's first value
        // group, so the call leaves a function value. The method binds the
        // whole first group at once, so wrap it in a closure that binds the
        // already-supplied args and takes the missing first-group slots as
        // fresh params; the method's return then curries any inner groups
        // (the caller applies them to this closure's result).
        if args.len() < first {
            let missing = first - args.len();
            let fresh: Vec<String> = (0..missing).map(|_| self.fresh_name("partial")).collect();
            let mut all_args = emitted.clone();
            all_args.extend(fresh.iter().cloned());
            // Box the closure as `any` — the body is uniformly `any`, so a
            // downstream curried application asserts it (`.(func(any) any)`)
            // before applying, which requires an interface value.
            let mut body = GoBlock::default();
            body.line(format!("return pkg.{method}({})", all_args.join(", ")));
            return Ok(format!("any({})", render_go_closure(&fresh, &body)));
        }
        let mut call = format!("pkg.{method}({})", emitted[..first].join(", "));
        let mut consumed = first;
        for arity in group_arities.iter().skip(1) {
            if consumed >= emitted.len() {
                break;
            }
            let slice = &emitted[consumed..(consumed + arity).min(emitted.len())];
            call = go_apply_body(&call, slice);
            consumed += arity;
        }
        Ok(call)
    }

    /// `LowModuleCall { mangled, args }` → `pkg.<method>(<args>)` where
    /// `<method>` is the resolved module-fn method (use-imported name via
    /// `selective_imports`, else a same-module bare name). The body is uniformly
    /// `any`, so value-args pass through with no narrowing (module-fn
    /// params are all `any`).
    ///
    /// The method takes the fn's **first** value group; inner groups are
    /// returned as nested closures (see [`render_module_fns`]). A call
    /// supplying more args than the first group spans subsequent groups —
    /// each extra group is applied to the returned closure. A call
    /// supplying *fewer* args than the first group is a value-leaving
    /// partial: it is wrapped in a closure binding the missing first-group
    /// slots (see [`Self::emit_grouped_method_call`]).
    fn emit_module_call(
        &mut self,
        mangled: &str,
        type_args: &[Type<Routed>],
        args: &[Expr<Routed>],
        sig: &crate::ast::Signature<Routed>,
        ret_ty: Option<&Type<Routed>>,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let method = match self.selective_imports.get(mangled) {
            Some(m) => m.clone(),
            None => module_fn_method_name(self.module_key, mangled),
        };
        let semantic = ret_ty.and_then(|ret| {
            let module = &self.package.module(self.module_key)?.module;
            let values = std::collections::HashMap::new();
            let profile = crate::backends::reconstruct::RoutedBodyTypes {
                package: self.package,
                module,
                type_params: &self.type_params,
                values: &values,
            };
            crate::backends::reconstruct::ReconProfile::module_fn_value_type(
                &profile,
                mangled,
                sig,
                ret.span(),
            )
        });
        self.emit_grouped_method_call(&method, type_args, args, sig, semantic.as_ref(), out)
    }

    /// Lower an expression-valued conditional into Go statement control
    /// flow targeting the enclosing expression's destination.
    fn emit_conditional(
        &mut self,
        cond: &Expr<Routed>,
        then_branch: &Expr<Routed>,
        else_branch: &Expr<Routed>,
        destination: GoDestination<'_>,
        out: &mut GoBlock,
    ) -> Result<(), EmitError> {
        if let Some(native) =
            crate::backends::boolean::native_boolean(cond, then_branch, else_branch)
        {
            use crate::backends::boolean::NativeBoolean;
            let inline = |value: &Expr<Routed>| match value {
                Expr::BoolLit { value, .. } => Some(value.to_string()),
                Expr::LowBoundRef { name, .. } => Some(format!(
                    "kioDeferredBodyValue(pkg.host, {}).(bool)",
                    self.local_name(name)
                )),
                _ => None,
            };
            let suffix = match native {
                NativeBoolean::And(right) => inline(right).map(|right| format!(" && ({right})")),
                NativeBoolean::Or(right) => inline(right).map(|right| format!(" || ({right})")),
                NativeBoolean::Not => Some(String::new()),
            };
            if let Some(suffix) = suffix {
                let c = self.emit_bool(cond, out)?;
                let prefix = if matches!(native, NativeBoolean::Not) {
                    "!"
                } else {
                    ""
                };
                destination.write(out, format!("{prefix}({c}){suffix}"));
                return Ok(());
            }
        }
        let c = self.emit_bool(cond, out)?;
        out.open(format!("if {c}"));
        self.emit_into(then_branch, destination, out)?;
        out.else_open();
        self.emit_into(else_branch, destination, out)?;
        out.close();
        Ok(())
    }

    /// Render an expression in `Bool` position, narrowing the erased
    /// value to Go `bool`. A bool literal renders directly.
    fn emit_bool(&mut self, e: &Expr<Routed>, out: &mut GoBlock) -> Result<String, EmitError> {
        match e {
            Expr::BoolLit { value, .. } => Ok(format!("{value}")),
            other => {
                let v = self.emit_value(other, out)?;
                Ok(format!("kioDeferredBodyValue(pkg.host, {v}).(bool)"))
            }
        }
    }

    /// A product `(A & B & C)` → the nested-binary erased value
    /// `[]any{a, []any{b, c}}` (the JS backend's representation, in Go's
    /// universal `[]any`). `[0]` is the head slot, `[1]` the nested
    /// remainder. Matches `emit_project`'s peel. Adapts a fn-valued item
    /// to its product-slot's grouping (from the tuple's inhabited type
    /// `synth_ty`): a host-fn value stored in a `(F & …)` slot whose
    /// `F` is a `(product) -> R` is wrapped so a later projection +
    /// product-spread call reaches its N-param form. A non-function slot,
    /// or a non-fn-value item, is emitted unchanged.
    fn emit_tuple_typed(
        &mut self,
        items: &[Expr<Routed>],
        synth_ty: &Type<Routed>,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let n = items.len();
        if n == 0 {
            return Ok("(Unit{})".to_owned());
        }
        let slots = Type::right_spine_product(synth_ty);
        let item_refs: Vec<&Expr<Routed>> = items.iter().collect();
        let mut free = std::collections::HashSet::new();
        crate::pass::typecheck_core::collect_free_type_vars(synth_ty, &mut free);
        let deferred = n == 2
            && self
                .type_params
                .iter()
                .any(|binder| free.contains(&binder.name));
        let value = if let Some(plan) =
            bound_product_rebuild_plan(&item_refs, NominalValueRepresentation::Retained)
        {
            self.emit_tuple_with_cached_slots(&item_refs, Some(&slots), &plan, deferred, out)?
        } else {
            let mut rendered = Vec::with_capacity(n);
            for i in 0..n {
                rendered.push(self.emit_tuple_item(items, &slots, i, out)?);
            }
            Self::emit_tuple_from_rendered(&rendered, deferred)
        };
        Ok(value)
    }

    /// Emit tuple item `i`, adapting it to slot `i`'s function-type
    /// grouping when both are present.
    fn emit_tuple_item(
        &mut self,
        items: &[Expr<Routed>],
        slots: &[&Type<Routed>],
        i: usize,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let v = self.emit_value(&items[i], out)?;
        match slots.get(i) {
            Some(slot) if matches!(slot, Type::Function { .. }) => {
                Ok(self.adapt_fn_value_for_type(v, &items[i], slot))
            }
            _ => Ok(v),
        }
    }

    fn emit_tuple_from_rendered(rendered: &[String], deferred: bool) -> String {
        let n = rendered.len();
        debug_assert!(n > 0);
        if deferred {
            debug_assert_eq!(n, 2);
            return format!(
                "any(kioDeferredProduct{{{}, {}}})",
                rendered[0], rendered[1]
            );
        }
        let mut acc = rendered[n - 1].clone();
        for head in rendered[..n - 1].iter().rev() {
            acc = format!("[]any{{{head}, {acc}}}");
        }
        format!("any({acc})")
    }

    fn emit_tuple_with_cached_slots(
        &mut self,
        items: &[&Expr<Routed>],
        slot_tys: Option<&[&Type<Routed>]>,
        plan: &ProductRebuildPlan,
        deferred: bool,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let slots_name = self.fresh_name("slots");
        let source = self.local_name(&plan.source);
        out.line(format!(
            "{slots_name} := kioProductSlots(pkg.host, {source}, {})",
            plan.source_arity
        ));
        let mut rendered = Vec::with_capacity(plan.slots.len());
        for (i, projected_slot) in plan.slots.iter().enumerate() {
            let value = match projected_slot {
                Some(slot) => format!("{slots_name}[{slot}]"),
                None => {
                    let item = items[i];
                    let value = self.emit_value(item, out)?;
                    match slot_tys.and_then(|slots| slots.get(i)).copied() {
                        Some(slot_ty) if matches!(slot_ty, Type::Function { .. }) => {
                            self.adapt_fn_value_for_type(value, item, slot_ty)
                        }
                        _ => value,
                    }
                }
            };
            rendered.push(value);
        }
        Ok(Self::emit_tuple_from_rendered(&rendered, deferred))
    }

    /// Project slot `index` (of `arity`) from the erased nested-binary product
    /// with the bounded runtime helper.
    fn emit_project(
        &mut self,
        target: &Expr<Routed>,
        index: usize,
        arity: usize,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let t = self.emit_value(target, out)?;
        Ok(format!("kioProductSlot(pkg.host, ({t}), {index}, {arity})"))
    }

    /// Inject `payload` as variant `variant` of `variants`.
    fn emit_inject(
        &mut self,
        payload: &Expr<Routed>,
        variant: usize,
        variants: usize,
        out: &mut GoBlock,
    ) -> Result<String, EmitError> {
        let p = self.emit_value(payload, out)?;
        Ok(format!("kioSumInject({p}, {variant}, {variants})"))
    }

    /// Match on a sum scrutinee by peeling it once to `(variant, payload)`.
    fn emit_match(
        &mut self,
        scrutinee: &Expr<Routed>,
        arms: &[crate::ast::EnrichedArm<Routed>],
        destination: GoDestination<'_>,
        out: &mut GoBlock,
    ) -> Result<(), EmitError> {
        let n = arms.len();
        if n == 0 {
            unreachable!(
                "Go emitter: EnrichedMatch with no arms; structural_recovery builds every \
                 EnrichedMatch from a sum's variants (recover_either / recover_dynamic_right \
                 yield >= 2 arms) and routes an uninhabited scrutinee through \
                 __absurd__/LowAbsurdCall, so a zero-arm match is unreachable"
            );
        }
        let scrutinee = self.emit_value(scrutinee, out)?;
        let variant = self.fresh_name("variant");
        let payload = self.fresh_name("payload");
        out.line(format!(
            "{variant}, {payload} := kioSumPayload(pkg.host, {scrutinee}, {n})"
        ));
        out.open(format!("switch {variant}"));
        for (i, arm) in arms.iter().enumerate() {
            out.line(format!("case {i}:"));
            out.indent();
            let ident = self.bind_local(&arm.param);
            out.line(format!("{ident} := {payload}"));
            out.line(format!("_ = {ident}"));
            self.emit_into(&arm.body, destination, out)?;
            self.locals.pop();
            out.dedent();
        }
        out.line("default:");
        out.indent();
        out.line("panic(\"kio erased body: invalid sum variant\")");
        out.dedent();
        out.close();
        Ok(())
    }

    /// `LowHostCall` → `pkg.host.<module>__<member>(<args>)`. The opaque
    /// prepared value heads map source ABI arguments through semantic slots;
    /// each source is evaluated once, then Unit/identity/right-nest groups
    /// expand through facade conversion in order. The prepared site governs
    /// public grouping; the Routed call retains its local type arguments and
    /// return type for body-local planning. A Unit-returning Host method runs
    /// as a statement before the erased body receives `Unit{}`.
    fn emit_low_host_call(
        &mut self,
        host_call: &Expr<Routed>,
        destination: GoDestination<'_>,
        out: &mut GoBlock,
    ) -> Result<(), EmitError> {
        let Expr::LowHostCall {
            name,
            module_path,
            type_args,
            args,
            ..
        } = host_call
        else {
            unreachable!("only Routed host calls use the Go host-call emitter")
        };
        let catalog = self.facades;
        let site_id = host_site_id(module_path, name);
        let site = catalog.site(&site_id).unwrap_or_else(|| {
            unreachable!(
                "the Routed host call `{module_path}.{name}` must have a prepared live facade site"
            )
        });
        let live = site.live().unwrap_or_else(|| {
            unreachable!("a Routed host call cannot select a retained facade site")
        });
        let entry = live.callable_entry().unwrap_or_else(go_facade_invariant);
        let slots = entry
            .stages()
            .iter()
            .filter_map(GoLiveHeadStage::value_stage)
            .flat_map(|stage| {
                stage
                    .public_parameters()
                    .unwrap_or_else(go_facade_invariant)
            })
            .collect::<Vec<_>>();
        let mut expected_source_arguments = 0usize;
        for stage in entry.stages() {
            if let Some(type_stage) = stage.type_stage() {
                // A direct host call already consumed its source type
                // application, while the public Host method erases it. Still
                // validate the exact opaque live action before treating that
                // stage as declaration-erased.
                type_stage.require_invoke_nullary();
            } else if let Some(value_stage) = stage.value_stage() {
                expected_source_arguments += value_stage
                    .source_groups()
                    .unwrap_or_else(go_facade_invariant)
                    .len();
            }
        }
        if args.len() != expected_source_arguments {
            unreachable!(
                "the Routed host call `{module_path}.{name}` has {} source arguments but its \
                 prepared callable layout has {expected_source_arguments}",
                args.len()
            );
        }

        let returned_type = entry
            .returned()
            .boundary_type()
            .unwrap_or_else(go_facade_invariant);
        let returned_is_unit = matches!(
            entry.returned().view().unwrap_or_else(go_facade_invariant),
            super::facade::GoLiveFacadeUseView::Unit
        );
        let slot_types = slots
            .iter()
            .map(|slot| slot.boundary_type().unwrap_or_else(go_facade_invariant))
            .collect::<Vec<_>>();
        let signature = format!(
            "func({}){}",
            slot_types
                .iter()
                .map(|ty| ty.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            if returned_is_unit {
                String::new()
            } else {
                format!(" {returned_type}")
            }
        );
        let callee = self.fresh_name("host_callee");
        out.line(format!("var {callee} {signature}"));
        out.line(format!(
            "{callee} = pkg.host.{}",
            self.host_methods.get(module_path, name)
        ));

        let selected = entry
            .stages()
            .iter()
            .filter_map(GoLiveHeadStage::type_stage)
            .zip(type_args.iter())
            .map(|(stage, ty)| (stage.id(), ty))
            .collect::<Vec<_>>();
        let mut arguments = Vec::with_capacity(slots.len());
        let mut source_offset = 0usize;
        for stage in entry.stages() {
            let Some(value_stage) = stage.value_stage() else {
                continue;
            };
            let source_groups = value_stage
                .source_groups()
                .unwrap_or_else(go_facade_invariant);
            let end = source_offset + source_groups.len();
            let mut body_arguments = Vec::with_capacity(source_groups.len());
            for (source, argument) in source_groups.iter().zip(&args[source_offset..end]) {
                let value = self.emit_value(argument, out)?;
                let value = if let GoLiveValueSourceGroupView::Identity(slot) = source.view() {
                    if let Some((_, ty)) = slot
                        .bound_binder()
                        .and_then(|binder| selected.iter().find(|(id, _)| *id == binder))
                    {
                        self.attach_native_conversion(ty, &value)?
                    } else {
                        value
                    }
                } else {
                    value
                };
                body_arguments.push(value);
            }
            arguments.extend(self.expand_host_value_stage(
                value_stage,
                &source_groups,
                &body_arguments,
                out,
            )?);
            source_offset = end;
        }
        if source_offset != args.len() || arguments.len() != slots.len() {
            unreachable!(
                "the prepared Go host-call layout consumes its exact source and public \
                 inventories"
            );
        }
        let call = format!("{callee}({})", arguments.join(", "));
        if returned_is_unit {
            out.line(call);
            destination.write(out, "Unit{}");
        } else {
            let converted = facade_skin::convert(entry.returned(), &call, FfiDir::In, out, self)
                .unwrap_or_else(go_skin_invariant);
            let converted = if matches!(
                entry.returned().view().unwrap_or_else(go_facade_invariant),
                GoLiveFacadeUseView::Erased { .. }
            ) {
                self.attach_body_conversion(host_call, &converted)?
            } else {
                converted
            };
            destination.write(out, converted);
        }
        Ok(())
    }

    fn attach_native_conversion(
        &mut self,
        ty: &Type<Routed>,
        value: &str,
    ) -> Result<String, EmitError> {
        let mut free = std::collections::HashSet::new();
        crate::pass::typecheck_core::collect_free_type_vars(ty, &mut free);
        if self
            .type_params
            .iter()
            .any(|binder| free.contains(&binder.name))
        {
            return Ok(value.to_owned());
        }
        let module = &self
            .package
            .module(self.module_key)
            .expect("a routed Go body belongs to a package module")
            .module;
        let body = crate::backends::boundary_facade::prepare_body_facade(
            self.package,
            module,
            &self.type_params,
            ty,
            self.facades.prepared_sites(),
            self.facades.semantic_nominals(),
        )
        .unwrap_or_else(|error| {
            unreachable!("resolved Go argument facade planning failed: {error}")
        });
        let site = self
            .facades
            .body_site(&body)
            .unwrap_or_else(go_facade_invariant);
        let root = site.body_root().unwrap_or_else(go_facade_invariant);
        if matches!(
            root.view().unwrap_or_else(go_facade_invariant),
            GoLiveFacadeUseView::Erased { .. } | GoLiveFacadeUseView::Bottom
        ) {
            return Ok(value.to_owned());
        }
        self.body_requirements
            .record(&site)
            .unwrap_or_else(go_facade_invariant);
        let mut conversion = GoBlock::default();
        let mut names = FacadeFreshNames::new(format!(
            "host.(Host{})",
            self.facades.host_binding_arguments()
        ));
        let converted =
            facade_skin::convert(&root, "value", FfiDir::Out, &mut conversion, &mut names)
                .unwrap_or_else(go_skin_invariant);
        conversion.line(format!("return {converted}"));
        Ok(format!(
            "kioAttachDeferredNative({value}, func(host any, value any) any {{\n{}}})",
            indent_go_source(&conversion.source)
        ))
    }

    fn attach_body_conversion(
        &mut self,
        call: &Expr<Routed>,
        value: &str,
    ) -> Result<String, EmitError> {
        let module = &self
            .package
            .module(self.module_key)
            .expect("a routed Go body belongs to a package module")
            .module;
        let locals = std::collections::HashMap::new();
        let ty = crate::backends::reconstruct::RoutedBodyTypes {
            package: self.package,
            module,
            type_params: &self.type_params,
            values: &locals,
        }
        .value_type(call)
        .expect("a routed host call retains its resolved return type");
        let mut free = std::collections::HashSet::new();
        crate::pass::typecheck_core::collect_free_type_vars(&ty, &mut free);
        if self
            .type_params
            .iter()
            .any(|binder| free.contains(&binder.name))
        {
            return Ok(value.to_owned());
        }
        let body = crate::backends::boundary_facade::prepare_body_facade(
            self.package,
            module,
            &self.type_params,
            &ty,
            self.facades.prepared_sites(),
            self.facades.semantic_nominals(),
        )
        .unwrap_or_else(|error| unreachable!("resolved Go body facade planning failed: {error}"));
        let site = self
            .facades
            .body_site(&body)
            .unwrap_or_else(go_facade_invariant);
        let root = site.body_root().unwrap_or_else(go_facade_invariant);
        if matches!(
            root.view().unwrap_or_else(go_facade_invariant),
            GoLiveFacadeUseView::Erased { .. } | GoLiveFacadeUseView::Bottom
        ) {
            return Ok(value.to_owned());
        }
        self.body_requirements
            .record(&site)
            .unwrap_or_else(go_facade_invariant);
        let ty = root.boundary_type().unwrap_or_else(go_facade_invariant);
        let mut body = GoBlock::default();
        let mut names = FacadeFreshNames::new(format!(
            "host.(Host{})",
            self.facades.host_binding_arguments()
        ));
        let converted = facade_skin::convert(
            &root,
            &format!("kioNative[{ty}](value)"),
            FfiDir::In,
            &mut body,
            &mut names,
        )
        .unwrap_or_else(go_skin_invariant);
        body.line(format!("return {converted}"));
        Ok(format!(
            "kioDeferredBodyValue(pkg.host, kioAttachDeferredBody({value}, func(host any, value any) any {{\n{}}}))",
            indent_go_source(&body.source)
        ))
    }

    /// Resolve a role-typed atom `Type::Path` to its `Role` via the role
    /// table, or `None` for a non-role / structural / unit type. Host-type
    /// identity is the Routed path's exact `(module, name)` pair.
    fn atom_role_of(&self, ty: &Type<Routed>) -> Option<Role> {
        exact_host_role(self.roles, ty)
    }

    /// Render an integer literal at its annotated role's Go type. The
    /// role comes from the checked annotation required by Routed.
    fn emit_int_lit(&self, digits: &str, annotation: &Type<Routed>) -> Result<String, EmitError> {
        let role = self.literal_role(annotation)?;
        Ok(go_typed_int(role_to_go_type(role), digits))
    }

    /// Render a float literal at its annotated role's Go type.
    fn emit_float_lit(&self, digits: &str, annotation: &Type<Routed>) -> Result<String, EmitError> {
        let role = self.literal_role(annotation)?;
        let typ = role_to_go_type(role);
        if digits == "-0.0" {
            // Go's constant arithmetic discards a zero sign. Negating a typed
            // variable constructs the selected IEEE value without an import.
            Ok(format!("func() {typ} {{ var zero {typ}; return -zero }}()"))
        } else {
            Ok(format!("{typ}({digits})"))
        }
    }

    /// The role a literal's annotation resolves to. The annotation is a
    /// `Type::Path` to a role-typed host type.
    fn literal_role(&self, annotation: &Type<Routed>) -> Result<Role, EmitError> {
        Ok(self.atom_role_of(annotation).expect(
            "Go emitter: check_literal_annotation established an exact role-typed host annotation",
        ))
    }
}

/// The declared type of every value parameter across all value groups
/// of a signature, in order. `None` for a value param with no declared
/// type. Used to adapt a fn-value argument to its declared slot's
/// grouping at a module-call site.
fn sig_all_value_param_types(sig: &crate::ast::Signature<Routed>) -> Vec<Option<Type<Routed>>> {
    host_sig_value_param_types(sig)
}

/// The declared type of each value parameter of a host fn signature, in
/// order (a type-binder param carries no runtime arg and is skipped).
/// `None` for a value param with no declared type (rare at Routed).
fn host_sig_value_param_types(sig: &crate::ast::Signature<Routed>) -> Vec<Option<Type<Routed>>> {
    value_group_param_types(sig).into_iter().flatten().collect()
}

/// Render a Go integer-typed literal. `*big.Int` (the `i128` / `u128`
/// roles) has no literal syntax and `big.NewInt` only takes an `int64`,
/// which a full-width i128 / u128 literal overflows; so a big.Int
/// literal is parsed from its exact decimal text via `SetString`, which
/// is correct at every magnitude. A fixed-width role renders as a direct
/// conversion.
fn go_typed_int(go_ty: &str, digits: &str) -> String {
    if go_ty == "*big.Int" {
        // `SetString` returns `(*big.Int, bool)`; the text is emitter-
        // controlled decimal, so the parse cannot fail — an IIFE drops
        // the ok flag and yields the value.
        format!(
            "func() *big.Int {{ v, _ := new(big.Int).SetString(\"{digits}\", 10); return v }}()"
        )
    } else {
        format!("{go_ty}({digits})")
    }
}

/// Render a Kio string value as a Go double-quoted string literal,
/// escaping the characters Go's lexer requires.
fn go_string_lit(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Go forbids a byte order mark even inside a string token.
            c if c.is_control() || c == '\u{feff}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The Go local identifier for a Kio binder `name`. Prefixed with `k_`
/// so it never collides with a Go keyword or the emitter's own `pkg` /
/// `host` identifiers, and so a Kio name spelled like a Go reserved word
/// (`type`, `range`, …) stays valid.
fn go_local_ident(name: &str) -> String {
    format!("k_{name}")
}

/// The Go function type a body closure of value-arity `arity` is
/// asserted to before application: `func(any, …, any) any` with `arity`
/// `any` parameters. A nullary closure is `func() any`.
fn go_closure_type(arity: usize) -> String {
    let params = vec!["any"; arity].join(", ");
    format!("func({params}) any")
}

/// Materialize the erased body function at the point of application so
/// forwarding and storage can keep deferred host arrow conversions intact.
fn go_apply_body(callee: &str, arguments: &[String]) -> String {
    let function = go_closure_type(arguments.len());
    format!(
        "kioDeferredBodyValue(pkg.host, {callee}).({function})({})",
        arguments.join(", ")
    )
}

/// Peel every leading `Forall` binder off a type, yielding its body
/// (the host supplies no type arguments, so the binders erase). Returns
/// the type unchanged if it is not a `Forall`.
fn peel_forall(ty: &Type<Routed>) -> &Type<Routed> {
    let mut t = ty;
    while let Type::Forall { body, .. } = t {
        t = body;
    }
    t
}

/// The Go access expression for slot `i` of an `n`-slot right-nested
/// binary product held in `v_expr` (an `any`). Slot 0 is
/// `v.([]any)[0]`; slot k (0 < k < n-1) peels `[1]` k times then `[0]`;
/// the last slot peels `[1]` n-1 times. Same nesting as the body's
/// `emit_project`; used to peel a destructured product param into its
/// binders (see [`BodyEmitter::adapt_fn_value_for_type`]).
fn product_param_slot_access(v_expr: &str, i: usize, n: usize) -> String {
    format!("kioProductSlot(pkg.host, {v_expr}, {i}, {n})")
}
