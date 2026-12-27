//! Swift backend — profile and lowering entry points.
//!
//! The lowering produces one module's [source files](SwiftPackage::into_files).
//! The build writer arranges them for SwiftPM or for direct compilation
//! according to the [Swift contract](../../../../specs/backends/swift.md#output-layout).
//! The module name defaults to the [package namespace](crate::backends::namespace).
//! A target can set it with `naming { module "Billing" }`. Swift sources carry
//! no module declaration, so `API.swift` records the name for `-module-name`.
//!
//! Swift's execution interfaces are **erased**: canonical native values flow
//! inside `Any`. Private witnesses retain the types selected at each lexical
//! type stage and construct exact product, sum, function, and nominal nodes.
//! Generic substitution therefore preserves the representation even beneath
//! opaque host applications; there is no payload-driven type reconstruction.
//!
//! Swift's skin is the **native-sum** end of the erased-static family:
//! sums become a native `enum` with associated values, matched by an
//! exhaustive `switch`; products become `struct`s; and the host record is a
//! `protocol`. Memory is ARC — automatic from the body's view.

use super::{FieldAccessStyle, Profile, RuntimeSupport};

pub mod emit;
#[cfg(feature = "cli")]
mod history;
mod rows;
pub mod runtime;
pub mod skin;
mod stages;
mod value;

pub use emit::{EmitError, SwiftPackage, lower_package, lower_package_with_signature};
#[cfg(feature = "cli")]
pub(crate) use emit::{lower_package_with_history, swift_string_lit};
#[cfg(feature = "cli")]
pub(crate) use history::SwiftHistoryIndex;
pub use runtime::{RUNTIME_SUPPORT_FILE_CONTENT, RUNTIME_SUPPORT_FILE_PATH};

/// The Swift backend's profile.
///
/// Swift has native records (`struct`) **and** native sums-with-payload
/// (`enum` with associated values, matched by an exhaustive `switch`) —
/// the native-sum end of the erased-static family. Field access is named
/// (`s.f0`). Swift requires explicit type declarations (the emitter
/// generates binary generic structural carriers and declaration-owned nominal
/// carriers). Swift manages memory with ARC — automatic from the
/// body's perspective, so the body threads no ownership annotations
/// (`gc: true`).
///
/// `runtime_support: EmbeddedFile` shares the witness
/// construction, and structural projection helpers in `KioRuntime.swift`.
pub fn profile() -> Profile {
    Profile {
        native_records: true,
        native_sums: true,
        native_match: true,
        field_access: FieldAccessStyle::Named,
        requires_explicit_type_decls: true,
        gc: true,
        runtime_support: RuntimeSupport::EmbeddedFile {
            path: runtime::RUNTIME_SUPPORT_FILE_PATH,
        },
    }
}
