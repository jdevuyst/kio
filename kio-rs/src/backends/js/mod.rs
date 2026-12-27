//! JavaScript backend — profile and lowering entry points.
//!
//! Implementation lives in [`emit`], which consumes
//! `Module<Routed>` (post-resolution-lowering) and writes an ES module
//! exporting `create(host)` and product views. Each `Expr::Low*` variant
//! produced by [`crate::pass::route::route_package`] has a per-variant
//! emit helper in `emit`; the renderer drops to syntactic
//! templating with no per-call-site classification. This wrapper
//! exposes the per-backend convention every backend follows: a
//! [`profile()`] descriptor plus the lowering's `lower_*` entry
//! points exported by name. The framework in [`super`] documents
//! the contract.
//!
//! The FFI shape — what a host sees at the boundary — is settled in
//! [`specs/backends/js.md`](../../../../specs/backends/js.md):
//! binary JS objects for products and sums, native types per the
//! `role(...)` table and JS functions for exported functions.

pub mod emit;
pub(crate) mod return_names;
pub(crate) mod rows;
#[cfg(feature = "cli")]
pub(crate) use emit::lower_package_to_factory_module_with_histories;
#[cfg(feature = "cli")]
pub(crate) use return_names::{HostNameHistory, ReturnNameHistory};

use super::{FieldAccessStyle, Profile, RuntimeSupport};

/// The JS backend's profile.
///
/// Object properties carry fields and sum tags. JavaScript has neither
/// sum types nor native match expressions.
pub fn profile() -> Profile {
    Profile {
        native_records: true,
        native_sums: false,
        native_match: false,
        field_access: FieldAccessStyle::Bracket,
        requires_explicit_type_decls: false,
        gc: true,
        // JS has native fn values and dynamic typing — every
        // wrap / erase / identity helper is a one-liner the
        // per-variant emit writes inline. No runtime-support file
        // is written. See `super` module's § Runtime-support
        // library convention.
        runtime_support: RuntimeSupport::None,
    }
}

pub use crate::backends::js::emit::{
    EmitError, lower_package_to_factory_module, lower_package_to_factory_module_cached,
    lower_package_to_factory_module_with_changelog,
};
