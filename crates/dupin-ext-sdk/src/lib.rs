mod build;
pub mod dev;
pub mod fixture;
mod manifest;
mod scaffold;
mod types;

pub use build::{BuildOptions, Built, Rolldown, build};
pub use dupin_js_runtime::Diagnostic;
pub use manifest::PackageInfo;
pub use scaffold::{Template, scaffold};
pub use types::{DECLARATIONS_FILE, Types, api_version, check_types, package_types, update_types};

pub(crate) const DECLARATIONS: &str = include_str!("../../../sdk/dupin.d.ts");

#[cfg(test)]
mod tests;
