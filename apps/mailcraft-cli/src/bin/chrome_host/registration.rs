//! Register only in the Chrome user-data directory explicitly named on the command line, for the
//! unpacked extension and, once MailCraft is built knowing its ID, the Chrome Web Store's.
use super::{STORE_EXTENSION_ID, extension_origins, frame::invalid};
use serde_json::json;
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

pub(super) fn install(profile: &Path) -> io::Result<()> {
    let root = profile.canonicalize()?;
    if !profile.is_absolute() || !root.is_dir() {
        return Err(invalid());
    }
    let folder = root.join("NativeMessagingHosts");
    match fs::create_dir(&folder) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        other => other?,
    }
    if !folder.symlink_metadata()?.is_dir() {
        return Err(invalid());
    }
    let expected = serde_json::to_vec_pretty(&json!({
        "name":"org.mailcraft.chrome_tab",
        "description":"Share a selected Chrome tab with one MailCraft chat",
        "path":std::env::current_exe()?.canonicalize()?,
        "type":"stdio",
        "allowed_origins":extension_origins(STORE_EXTENSION_ID),
    }))
    .map_err(|_| invalid())?;
    let target = folder.join("org.mailcraft.chrome_tab.json");
    let temporary = folder.join(format!(".mailcraft-{}", random_name()?));
    let mut f = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary)?;
    let save = (|| {
        f.write_all(&expected)?;
        f.sync_all()?;
        match fs::hard_link(&temporary, &target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && target.symlink_metadata()?.is_file() => {
                // A second identical install succeeds, but never replace someone else's host.
                let mut existing = Vec::new();
                fs::File::open(&target)?.take((expected.len() + 1) as u64).read_to_end(&mut existing)?;
                if existing == expected { Ok(()) } else { Err(e) }
            }
            Err(e) => Err(e),
        }
    })();
    let _ = fs::remove_file(temporary);
    save
}

/// A name no one can guess, for the file written before it's put in place.
fn random_name() -> io::Result<String> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
