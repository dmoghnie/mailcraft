//! A backup restored from the window (gap 20), asked for in File › Options › Data files: carried
//! out as MailCraft starts, after it holds its data folder against a second MailCraft and before
//! anything opens the data folder, its data files or the agents' store
//! (`location::backups::apply_pending_restore`). How it went is said once as the window opens.
//! Should the folders set aside not go back after a restore that failed, MailCraft doesn't start
//! on what's left: it says where they are and leaves, and the next start tries again.
//!
//! A backup locked with a password is opened with the one the window kept in the keychain as
//! the restore was asked for ([`BackupKey::Restore`]); once nothing waits for it any more (done,
//! or not done), it's forgotten there.

use std::path::{Path, PathBuf};

use mailcraft_engine::model::dates::{Clock, civil};
use mailcraft_engine::model::job::BackupKey;
use mailcraft_engine::store::location::backups::{NotRestored, Password, apply_pending_restore, pending_restore};
use mailcraft_net::worker::Credentials;
use mailcraft_ui_egui::RestoredAtStart;

/// The restore asked for on `root`'s MailCraft, carried out, a locked backup opened with the
/// password `keys` keeps for it: none when none was. MailCraft ends here when it couldn't put
/// its own folders back.
pub(crate) fn at_start(root: &Path, keys: &dyn Credentials) -> Option<RestoredAtStart> {
    let now = chrono::Local::now();
    let clock = Clock::new(now.timestamp(), now.offset().local_minus_utc());
    let password = pending_restore(root).filter(|p| p.locked).and_then(|_| keys.get_key(BackupKey::Restore.name())).map(Password::new);
    let outcome = apply_pending_restore(root, &civil(clock.now, &clock), password.as_ref());
    drop(password);
    if pending_restore(root).is_none() {
        keys.delete_key(BackupKey::Restore.name());
    }
    Some(match outcome? {
        Ok(done) => RestoredAtStart::Done { from: shown(&done.from), aside: done.aside.iter().map(|p| shown(p)).collect(), outside: done.outside },
        Err(NotRestored { stuck, why, .. }) if !stuck.is_empty() => stop(&why, &stuck),
        Err(NotRestored { from, why, .. }) => {
            RestoredAtStart::NotDone { from: if from.as_os_str().is_empty() { String::new() } else { shown(&from) }, why }
        }
    })
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// The folders `stuck` didn't go back after a restore that failed (`why`): said, in a message box
/// too, and MailCraft ends rather than start without them.
fn stop(why: &str, stuck: &[PathBuf]) -> ! {
    let folders = stuck.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
    let said = format!(
        "A backup couldn't be restored ({why}), and MailCraft couldn't put its own folders back. They're kept here:\n{folders}\n\nClose any program that may be using them, then open MailCraft again: it tries once more."
    );
    super::super::say(&said);
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("MailCraft")
        .set_description(&said)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use mailcraft_engine::store::location::backups::{ask_restore, back_up, restore_file};
    use mailcraft_net::worker::MemoryCredentials;

    use super::*;

    /// A restore asked for is done as MailCraft starts, and told to the window as done, with the
    /// folders set aside; one whose backup went missing is told as not done; none asked, nothing.
    #[test]
    fn a_restore_asked_for_is_done_at_the_start_and_told_to_the_window() {
        let top = std::env::temp_dir().join(format!("mailcraft-start-restore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let (root, files, backup) = (top.join("MailCraft"), top.join("MailCraft Files"), top.join("Backups").join("b"));
        for (dir, what) in [(&root, "accounts.json"), (&files, "zoe@studio.example.mailcraft")] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(what), b"kept").unwrap();
        }
        assert_eq!(at_start(&root, &MemoryCredentials::default()), None, "none asked for");
        back_up(&root, &files, &backup, &[], None).unwrap();
        ask_restore(&backup, &root, &files, 0, None).unwrap();
        match at_start(&root, &MemoryCredentials::default()) {
            Some(RestoredAtStart::Done { from, aside, outside }) => {
                assert_eq!(from, backup.display().to_string());
                assert_eq!(aside.len(), 2, "{aside:?}");
                assert!(outside.is_empty());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), b"kept");
        assert!(!restore_file(&root).unwrap().exists());
        ask_restore(&backup, &root, &files, 0, None).unwrap();
        std::fs::remove_dir_all(&backup).unwrap();
        assert!(
            matches!(at_start(&root, &MemoryCredentials::default()), Some(RestoredAtStart::NotDone { from, .. }) if from == backup.display().to_string())
        );
        let _ = std::fs::remove_dir_all(&top);
    }

    /// A locked backup asked for from the window is restored at the start with the password kept
    /// for it, which is forgotten then; with none kept (or another), it's told as not done,
    /// everything kept as it was, and nothing waits for a start that can't open it.
    #[test]
    fn a_locked_backup_is_restored_at_the_start_with_the_password_kept_for_it() {
        let top = std::env::temp_dir().join(format!("mailcraft-start-restore-locked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let (root, files, backup) = (top.join("MailCraft"), top.join("MailCraft Files"), top.join("Backups").join("b"));
        for (dir, what) in [(&root, "accounts.json"), (&files, "zoe@studio.example.mailcraft")] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(what), b"kept").unwrap();
        }
        let password = Password::new("studio pass");
        back_up(&root, &files, &backup, &[], Some(&password)).unwrap();
        std::fs::write(files.join("zoe@studio.example.mailcraft"), b"changed since").unwrap();
        let keys = MemoryCredentials::default();

        ask_restore(&backup, &root, &files, 0, Some(&password)).unwrap();
        let not_done = at_start(&root, &keys);
        assert!(matches!(&not_done, Some(RestoredAtStart::NotDone { why, .. }) if why.contains("locked")), "{not_done:?}");
        assert_eq!(std::fs::read(files.join("zoe@studio.example.mailcraft")).unwrap(), b"changed since");
        assert!(pending_restore(&root).is_none());

        ask_restore(&backup, &root, &files, 0, Some(&password)).unwrap();
        keys.set_key(BackupKey::Restore.name(), "studio pas").unwrap();
        let wrong = at_start(&root, &keys);
        assert!(matches!(&wrong, Some(RestoredAtStart::NotDone { why, .. }) if why.contains("isn't the backup's password")), "{wrong:?}");
        assert_eq!(keys.get_key(BackupKey::Restore.name()), None, "forgotten");

        ask_restore(&backup, &root, &files, 0, Some(&password)).unwrap();
        keys.set_key(BackupKey::Restore.name(), "studio pass").unwrap();
        assert!(matches!(at_start(&root, &keys), Some(RestoredAtStart::Done { .. })));
        assert_eq!(std::fs::read(files.join("zoe@studio.example.mailcraft")).unwrap(), b"kept");
        assert_eq!(keys.get_key(BackupKey::Restore.name()), None, "forgotten once done");
        let _ = std::fs::remove_dir_all(&top);
    }
}
