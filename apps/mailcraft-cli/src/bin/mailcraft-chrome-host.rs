//! Chrome starts this helper for the single extension registered in its native host manifest.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(unix)]
#[path = "chrome_host/bridge.rs"]
mod bridge;
#[cfg(unix)]
#[path = "chrome_host/files.rs"]
mod files;
#[cfg(unix)]
#[path = "chrome_host/frame.rs"]
mod frame;
#[cfg(unix)]
#[path = "chrome_host/local.rs"]
mod local;

#[cfg(unix)]
#[path = "chrome_host/registration.rs"]
mod registration;

const EXTENSION_ORIGIN: &str = "chrome-extension://hecenaaoaagpildnabfcooodpdogbbad/";

fn main() -> std::process::ExitCode {
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--register-profile")) {
        let args: Vec<_> = std::env::args_os().skip(2).collect();
        if let [profile] = args.as_slice()
            && registration::install(std::path::Path::new(profile)).is_ok()
        {
            return std::process::ExitCode::SUCCESS;
        }
        return std::process::ExitCode::FAILURE;
    }
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(EXTENSION_ORIGIN)) {
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(unix)]
    if bridge::run().is_ok() {
        return std::process::ExitCode::SUCCESS;
    }
    std::process::ExitCode::FAILURE
}
