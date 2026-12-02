#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod macos;

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "macos")]
    return macos::main();

    #[cfg(not(target_os = "macos"))]
    {
        eprintln!("dupin-search-quality uses macOS app and system command fixtures");
        std::process::ExitCode::FAILURE
    }
}
