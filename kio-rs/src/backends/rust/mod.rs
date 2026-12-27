//! Rust backend — profile and lowering entry points.
//!
//! [`emit`] lowers a `Package<Routed>` to Rust sources. The build target's
//! [output mode](../../../../specs/backends/rust.md#output-layout) determines
//! whether the crate also receives a Cargo manifest.

use super::{FieldAccessStyle, Profile, RuntimeSupport};

pub mod emit;
pub mod runtime;
pub mod thread_safety;

pub use runtime::{
    RUNTIME_SUPPORT_FILE_CONTENT, RUNTIME_SUPPORT_FILE_PATH, RUNTIME_SUPPORT_MODULE,
};
pub use thread_safety::ThreadSafety;

/// Field access is named because products share a binary struct even
/// when a caller converts one to a native tuple.
pub fn profile() -> Profile {
    Profile {
        native_records: true,
        native_sums: true,
        native_match: true,
        field_access: FieldAccessStyle::Named,
        requires_explicit_type_decls: true,
        gc: false,
        runtime_support: RuntimeSupport::EmbeddedFile {
            path: runtime::RUNTIME_SUPPORT_FILE_PATH,
        },
    }
}

pub use emit::{
    EmitError, LowerOptions, RustCrate, lower_package, lower_package_with_options,
    lower_package_with_signature_file,
};
#[cfg(feature = "cli")]
pub(crate) use emit::{
    RustNameHistories, RustNameHistory, emit_cargo_toml, lower_package_with_history,
};
