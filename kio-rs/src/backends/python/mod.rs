//! Python backend — profile and lowering entry points.
//!
//! The Python backend is type-erased: generated package code embeds the
//! routed Kio package as backend-neutral IR and evaluates it with a small
//! Python runtime. The host-facing boundary remains shaped by the shared
//! backend contract: products and sums cross as keyed dictionaries,
//! every explicit newtype crosses as a declaration-specific sealed nominal
//! carrier, function values are bridged at call time, and the package
//! exposes a branded `create_<value-brand>(host)` factory (the module stem is the
//! package namespace — the kio package name by default, or the `namespace`
//! build-block key).
//!
//! The generated import package pairs runtime `__init__.py` with the typed
//! entry `__init__.pyi` and private stub shards ([`stub`]). The stubs describe
//! the same `create_<value-brand>` surface so Pyright and mypy can check host
//! integrations without analyzing the embedded interpreter.

use super::{FieldAccessStyle, Profile, RuntimeSupport};

pub mod emit;
mod history;
pub(crate) use history::PythonNameHistory;
pub mod stub;
mod stub_fragment;

pub use emit::lower_package_with_changelog;
pub use emit::{
    EmitError, lower_package, lower_package_to_module, lower_package_to_module_with_signature,
};
pub use stub::{
    PythonStubPackage, lower_package_to_stub, lower_package_to_stub_package,
    lower_package_to_stub_package_with_signature, lower_package_to_stub_with_signature,
};

pub const PROFILE: Profile = Profile {
    native_records: false,
    native_sums: false,
    native_match: false,
    field_access: FieldAccessStyle::Bracket,
    requires_explicit_type_decls: false,
    gc: true,
    runtime_support: RuntimeSupport::None,
};

pub(crate) const RETURN_NAME_POLICY: super::return_names::ReturnNamePolicy =
    super::return_names::ReturnNamePolicy {
        preferred: |role, source| {
            let name = match role {
                super::return_names::ReturnNameRole::Nominal => {
                    super::public_names::host_name_core(source)
                }
                _ => source.to_owned(),
            };
            if super::namespace::is_python_keyword(&name) {
                format!("{name}_")
            } else {
                name
            }
        },
        family: |name| name.trim_end_matches('_').to_owned(),
        key: str::to_owned,
        fallback: |name, index| Some(format!("{name}{}", "_".repeat(index + 1))),
        reserved: std::collections::BTreeMap::new,
    };

use super::public_names::{PublicNameClaim, role_adapter_suffix};
use super::skin::FfiDir;
use std::collections::BTreeMap;

fn write_public_exports<'a>(out: &mut String, names: impl IntoIterator<Item = &'a str>) {
    out.push_str("__all__ = [\n");
    for name in names {
        out.push_str(&format!("    \"{name}\",\n"));
    }
    out.push_str("]\n");
}

fn role_adapter_id(owner: &str, leaf: &str, direction: FfiDir) -> String {
    format!("role:{owner}.{leaf}:{}", role_adapter_suffix(direction))
}

fn role_adapter_claims(owner: &str, leaf: &str) -> BTreeMap<String, PublicNameClaim> {
    [FfiDir::In, FfiDir::Out]
        .into_iter()
        .map(|direction| {
            let id = role_adapter_id(owner, leaf, direction);
            let claim = PublicNameClaim {
                id: id.clone(),
                scope: super::return_names::module_scope(""),
                preferred: format!(
                    "{}_{}",
                    leaf.to_ascii_lowercase(),
                    role_adapter_suffix(direction)
                ),
                is_module: false,
                is_source: false,
                forbidden_keys: Default::default(),
            };
            (id, claim)
        })
        .collect()
}

#[cfg(test)]
mod naming_tests {
    #[test]
    fn directional_role_names_preserve_source_words_and_affixes() {
        let leaf = "_Native_token__";
        let claim = |owner, direction| {
            let id = super::role_adapter_id(owner, leaf, direction);
            super::role_adapter_claims(owner, leaf).remove(&id).unwrap()
        };
        let to = claim("data/api", super::FfiDir::In);
        assert_eq!(to.preferred, "_native_token___to_kio");
        assert_eq!(
            claim("data/api", super::FfiDir::Out).preferred,
            "_native_token___from_kio"
        );
        let other = claim("data_api", super::FfiDir::In);
        assert_eq!(other.preferred, to.preferred);
        assert_ne!(other.id, to.id);
    }

    #[test]
    fn returned_nominals_use_native_type_names_and_keyword_escapes() {
        use crate::backends::return_names::ReturnNameRole;
        for (source, expected) in [
            ("Users", "Users"),
            ("_Box", "_Box"),
            ("Foo_bar", "FooBar"),
            ("Foo_", "Foo_"),
            ("True", "True_"),
            ("False", "False_"),
            ("None", "None_"),
        ] {
            assert_eq!(
                (super::RETURN_NAME_POLICY.preferred)(ReturnNameRole::Nominal, source),
                expected
            );
        }
    }
}
