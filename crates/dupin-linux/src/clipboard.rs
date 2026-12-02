use std::path::PathBuf;

use dupin_core::Item;

const UNSUPPORTED: &str = "The clipboard isn't supported on Linux yet.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    #[default]
    Allowed,
    Unasked,
    Restricted,
}

pub fn access() -> Access {
    Access::Restricted
}

pub fn access_item(_access: Access) -> Option<Item> {
    None
}

pub fn request_access() {}

pub fn copy_files(_paths: &[PathBuf]) -> Result<(), String> {
    Err(UNSUPPORTED.into())
}
