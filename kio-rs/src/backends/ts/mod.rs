//! TypeScript backend — profile and lowering entry points.
//!
//! TypeScript shares the JavaScript emitter. The `.d.ts` renderer uses
//! [`crate::backends::boundary_facade::PreparedBoundaryCallableSites`]
//! so each declaration describes the corresponding runtime value,
//! including binary product tails and opaque nominal handles.
//!
//! Sealed signatures can keep optional host properties in the declarations
//! and tuple helpers in both artifacts. Only live host functions participate
//! in factory validation and dispatch.
//!
//! The FFI shape — what a host sees at the boundary — is settled in
//! [`specs/backends/ts.md`](../../../../specs/backends/ts.md). The
//! framework in [`super`] documents the per-backend convention every
//! backend follows.

mod catalog_names;
pub mod emit;
#[cfg(feature = "cli")]
pub(crate) use catalog_names::TypeCatalogNameHistory;
#[cfg(feature = "cli")]
pub(crate) use emit::lower_package_to_dts_with_histories;

use super::{FieldAccessStyle, Profile, RuntimeSupport};

/// The TypeScript backend's profile.
///
/// Mirrors the JS profile ([`crate::backends::js::profile`]) because the
/// runtime body *is* the JS backend's `.js`, byte-identical: the
/// `typed-dynamic` family erases that runtime, which has native object records
/// and bracket access, no sum-with-payload primitive, no pattern-match, and is
/// garbage-collected, while the declaration skin remains exact.
/// `runtime_support: None` — the `.js` it ships needs no support file, and the
/// `.d.ts` adds no runtime helpers.
pub fn profile() -> Profile {
    Profile {
        native_records: true,
        native_sums: false,
        native_match: false,
        field_access: FieldAccessStyle::Bracket,
        requires_explicit_type_decls: false,
        gc: true,
        // The runtime artifact is the JS backend's `.js`; the `.d.ts`
        // skin adds no runtime helpers. No runtime-support file.
        runtime_support: RuntimeSupport::None,
    }
}

pub use crate::backends::ts::emit::{
    EmitError, lower_package_to_dts, lower_package_to_dts_with_changelog,
    lower_package_to_dts_with_signature,
};
