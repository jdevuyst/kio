//! Java backend — profile and lowering entry points.
//!
//! The Java backend emits a four-file typed facade over a serialized-IR
//! interpreter body — the `erased-static` family's declared divergence:
//! the body strategy is an interpreter rather than per-function compiled
//! code, while the observable contract stays the family's
//! (the **Family divergence — body strategy** paragraph in
//! `specs/backends/java.md`,
//! `specs/backends/README.md` § Language families). It emits: the source-named package handle (`<Handle>.java`), the
//! host contract (`<Handle>Host.java`), the boundary shape declarations
//! (`Shapes.java`), and the interpreter (`KioRuntime.java`), all under
//! the package namespace's directory. The body evaluates embedded
//! backend-neutral IR at runtime; the skin converts typed Java values to
//! the interpreter's documented boundary shapes.

use super::{FieldAccessStyle, Profile, RuntimeSupport};

mod callbacks;
pub mod emit;
#[cfg(feature = "cli")]
mod history;
mod naming;
pub mod skin;

#[cfg(feature = "cli")]
pub(crate) use emit::lower_package_with_history;
pub use emit::{EmitError, JavaPackage, lower_package};
#[cfg(feature = "cli")]
pub(crate) use history::JavaHistoryIndex;

/// The host interface and its companion facade must each fit one classfile component.
fn package_handle_name(source_package: &str) -> String {
    let mut name = super::namespace::source_package_type_name(source_package);
    if name.eq_ignore_ascii_case("Shapes")
        || name.eq_ignore_ascii_case("KioRuntime")
        || super::skin::windows_device_component(&name)
    {
        name.push_str("Package");
    }
    let limit = super::skin::NATIVE_ASCII_COMPONENT_MAX - "Host.class".len();
    name.truncate(name.floor_char_boundary(limit));
    name
}

pub fn profile() -> Profile {
    Profile {
        native_records: false,
        native_sums: false,
        native_match: false,
        field_access: FieldAccessStyle::Bracket,
        requires_explicit_type_decls: true,
        gc: true,
        // The interpreter ships as one of the backend's own four output
        // files (`KioRuntime.java`, under the package-namespace
        // directory), written by the java build arm — not through the
        // framework's fixed-path `EmbeddedFile` convention.
        runtime_support: RuntimeSupport::None,
    }
}
