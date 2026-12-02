//! Haskell backend — profile and lowering entry points.
//!
//! Emits a Cabal library from routed Kio. The root module exposes the
//! package handle and factory. Source modules expose their entries, and
//! host modules define the type families and capability classes that a
//! host implements for its context.
//!
//! Haskell type application represents higher-kinded Kio types directly.
//! Generated calls sequence host effects through the host's monad and
//! force bound values where Kio requires strict evaluation.

use super::{FieldAccessStyle, Profile, RuntimeSupport};

pub mod emit;
pub(crate) mod facade;
#[cfg(feature = "cli")]
mod history;
mod layout;
pub(crate) mod naming;
pub mod native;
mod path_plan;
pub mod reconstruct;
mod row_names;
pub mod runtime;
pub mod skin;
mod views;

#[cfg(feature = "cli")]
pub(crate) use emit::lower_package_with_history;
pub use emit::{EmitError, HaskellPackage, lower_package, lower_package_with_signature};
#[cfg(feature = "cli")]
pub(crate) use history::HaskellHistoryIndex;
pub(crate) use layout::default_cabal_package_name;

#[derive(Clone, Default)]
pub(crate) struct HaskellPublicHistory {
    modules: Vec<super::public_names::PublicNameDelta>,
    owner_items: Vec<super::public_names::PublicNameDelta>,
}
pub(crate) use runtime::runtime_declarations;

/// The Haskell backend's profile.
///
/// Haskell has native products **and** native sums-with-payload, so the
/// native-HKT family renders the IR at native types rather than erasing
/// it. Boundary-local pattern synonyms provide named field access while
/// closed structural families keep substitution stable. Haskell requires
/// explicit type declarations for these shared families, their boundary
/// aliases and patterns, and Kio `newtype` declarations.
/// Haskell is garbage-collected (`gc: true`).
///
/// `RuntimeSupport::None` means the generated package needs no external
/// runtime artifact. Support declarations live in its private modules.
pub fn profile() -> Profile {
    Profile {
        native_records: true,
        native_sums: true,
        native_match: true,
        field_access: FieldAccessStyle::Named,
        requires_explicit_type_decls: true,
        gc: true,
        runtime_support: RuntimeSupport::None,
    }
}
