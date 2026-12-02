mod helper;
mod host;
mod sandbox;
mod wire;

pub use dupin_js_runtime::ActionEffect;
pub use dupin_js_runtime::row::{held_link, is_held_link};
pub use dupin_js_runtime::{PageContext, ViewAnswer};
pub use helper::serve;
pub use host::{Compiled, Host, HostRequest, Launcher, NoServices, Services, Solo, Trust};
pub use wire::Preferences;

pub const SANDBOX_AVAILABLE: bool = cfg!(target_os = "macos");

pub const FLAG: &str = "--extension-host";

pub fn is_sandboxed() -> bool {
    sandbox::inherited()
}

#[cfg(any(test, feature = "testing"))]
#[macro_export]
macro_rules! skip_inside_a_sandbox {
    () => {{
        fn here() {}
        let test = ::std::any::type_name_of_val(&here).trim_end_matches("::here");
        if !$crate::SANDBOX_AVAILABLE || $crate::is_sandboxed() {
            assert!(
                ::std::env::var_os("DUPIN_REQUIRE_EXTENSION_HOST").is_none(),
                "{test} must start the extension host, but this environment has no extension sandbox available"
            );
            let _ = ::std::io::Write::write_all(
                &mut ::std::io::stderr(),
                format!("skipped {test}: the extension sandbox is unavailable here\n")
                    .as_bytes(),
            );
            return;
        }
    }};
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
