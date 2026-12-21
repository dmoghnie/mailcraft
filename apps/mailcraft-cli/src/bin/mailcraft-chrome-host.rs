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

/// The unpacked extension's origin: its ID follows from the `key` in its manifest.
const EXTENSION_ORIGIN: &str = "chrome-extension://hecenaaoaagpildnabfcooodpdogbbad/";
/// The ID the Chrome Web Store gives the extension, once the owner publishes it there: the
/// store's package has no `key`, so the store assigns its own. Set when MailCraft is built
/// (`MAILCRAFT_CHROME_STORE_ID`); the host then takes both, and registers both.
const STORE_EXTENSION_ID: Option<&str> = option_env!("MAILCRAFT_CHROME_STORE_ID");

/// The origins of the extensions that may start this host: the unpacked one, and the store's
/// when `store` is an extension ID (32 letters a to p).
fn extension_origins(store: Option<&str>) -> Vec<String> {
    let store = store.filter(|id| id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)));
    std::iter::once(EXTENSION_ORIGIN.to_string()).chain(store.map(|id| format!("chrome-extension://{id}/"))).collect()
}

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
    let caller = std::env::args_os().nth(1);
    if !extension_origins(STORE_EXTENSION_ID).iter().any(|origin| caller.as_deref() == Some(std::ffi::OsStr::new(origin))) {
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(unix)]
    if bridge::run().is_ok() {
        return std::process::ExitCode::SUCCESS;
    }
    std::process::ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_extension_is_allowed_beside_the_unpacked_one_only_when_its_id_is_one() {
        assert_eq!(extension_origins(None), [EXTENSION_ORIGIN]);
        let both = extension_origins(Some("abcdefghijklmnopabcdefghijklmnop"));
        assert_eq!(both, [EXTENSION_ORIGIN.to_string(), "chrome-extension://abcdefghijklmnopabcdefghijklmnop/".to_string()]);
        for bad in ["", "short", "abcdefghijklmnopabcdefghijklmnoq", "ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP", "abcdefghijklmnopabcdefghijklmno/"] {
            assert_eq!(extension_origins(Some(bad)), [EXTENSION_ORIGIN], "{bad}");
        }
    }
}
