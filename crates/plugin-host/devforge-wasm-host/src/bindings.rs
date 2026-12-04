//! Generated bindings and conversions between platform and WIT errors.

use devforge_base::Error;

wasmtime::component::bindgen!({
    path: "../../../wit/platform",
    world: "plugin-world",
    with: {
        "devforge:platform/process.child": crate::host::ChildProcess,
    },
});

/// WIT types plugins and the host exchange.
pub mod wit {
    pub use super::devforge::platform::entitlements::{Edition, LicenseInfo};
    pub use super::devforge::platform::http::{Request as HttpRequest, Response as HttpResponse};
    pub use super::devforge::platform::notifications::{Notification, Severity};
    pub use super::devforge::platform::process::{
        Command as ProcessCommand, Output as ProcessOutput,
    };
    pub use super::devforge::platform::types::Error as WitError;
    pub use super::devforge::platform::vfs::{FileKind, Metadata};
    pub use super::devforge::platform::workspace::Project;
}

pub(crate) fn to_wit(error: &Error) -> wit::WitError {
    wit::WitError {
        code: error.code().to_string(),
        params: error
            .params()
            .iter()
            .map(|(name, value)| (name.clone(), value.to_string()))
            .collect(),
    }
}

/// A plugin-reported error. Codes that are not valid error codes become
/// `plugin.error.invalid-code`.
pub(crate) fn from_wit(error: wit::WitError) -> Error {
    let base = Error::dynamic(error.code.clone())
        .unwrap_or_else(|| Error::new("plugin.error.invalid-code").with("code", error.code));
    error
        .params
        .into_iter()
        .fold(base, |acc, (name, value)| acc.with(name, value))
}
