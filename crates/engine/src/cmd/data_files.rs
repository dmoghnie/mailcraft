//! Commands: data files (Outlook's `.pst`, MailCraft's own) looked at, imported, stopped, gone on
//! with, kept as they are or started again; an account's own data file measured and made
//! smaller; and the data folder backed up, by hand or on a schedule.

use mailcraft_model::job::{CompactMode, StopHow};

use super::*;

fn compacting(s: &Session) -> Option<&'static str> {
    if s.compaction.running.is_empty() { Some("nothing is being compacted") } else { None }
}

fn backs_up(s: &Session) -> Option<&'static str> {
    if s.backs_up_folder() { None } else { Some("backups of a data folder aren't made here") }
}

fn backup_free(s: &Session) -> Option<&'static str> {
    backs_up(s).or_else(|| s.backups.running.as_ref().map(|_| "a backup is being made already"))
}

fn backing_up(s: &Session) -> Option<&'static str> {
    if s.backups.running.is_none() { Some("no backup is being made") } else { None }
}

/// The text param `k`: none when it isn't given (or is null), an error when it isn't text.
fn text_param(v: &Value, k: &str) -> Result<Option<String>, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(x) => x.as_str().map(|t| Some(t.to_string())).ok_or_else(|| CmdError::Params(format!("`{k}` must be text"))),
    }
}

/// A change to the backup schedule, from `backup.schedule`'s params.
fn backup_change(v: &Value) -> Result<crate::session::BackupChange, CmdError> {
    let keep = match v.get("keep") {
        None | Some(Value::Null) => None,
        Some(_) => Some(p::u64(v, "keep").ok_or_else(|| CmdError::Params("`keep` must be a number".into()))?),
    };
    Ok(crate::session::BackupChange { every: text_param(v, "every")?, keep, folder: text_param(v, "folder")? })
}

fn importing(s: &Session) -> Option<&'static str> {
    if s.import_running() { None } else { Some("nothing is being imported") }
}

/// A change to an age and what's done with old mail, from a command's params.
fn rule_change(v: &Value) -> crate::session::RuleChange {
    crate::session::RuleChange {
        older_than: p::u64(v, "olderThan"),
        unit: p::str(v, "unit").map(str::to_string),
        delete: p::bool(v, "delete"),
        path: p::str(v, "path").map(str::to_string),
    }
}

fn archiving(s: &Session) -> Option<&'static str> {
    if s.archiving.is_some() { Some("old mail is being archived already") } else { None }
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("account.inspectDataFile", "Look at a data file", "File › Open & Export", |s, v| {
            s.inspect_data_file(p::req_str(v, "path")?, p::bool(v, "again").unwrap_or(false))
        })
        .params(r#"{"path": string, "again"?: bool (look once more)} (asks once; call again for what it holds, and the account it's already open as)"#)
        // It reads a file on this computer: asked about every time, naming it (found in the
        // sixteenth review).
        .asks(),
        CommandSpec::new("account.importPst", "Open Outlook data file", "File › Open & Export", |s, v| {
            let path = p::req_str(v, "path")?.to_string();
            let changes = crate::session::Changes::parse(p::str(v, "changes"))?;
            s.import_pst(&path, p::bool(v, "again").unwrap_or(false), changes, p::bool(v, "takeOver").unwrap_or(false))
        })
        .params(r#"{"path": string (a .pst, .ost or .mailcraft data file; its mail goes into a new account on this computer, an Outlook file's copy beside it: archive.pst's in archive.mailcraft, gone on with when it's opened again), "again"?: bool (import it though it's already open as another account), "changes"?: "read" (the file changed since its copy was read, or it's open already: what it has new is added to the copy) | "keep" (the copy opened as it was read), "takeOver"?: bool (its copy is an account of another MailCraft data folder: take it over here; it's refused otherwise, naming that folder)}"#)
        .asks().ai_asks(),
        CommandSpec::new("account.newDataFile", "New data file", "File › Open & Export", |s, v| s.new_data_file(p::req_str(v, "path")?))
            .params(r#"{"path": string (a new .mailcraft file, there not yet, in a folder that is)} (a mailbox of its own on this computer, as Outlook's New Outlook Data File: named after the file, Deleted Items in it, its mail kept in that file; removed, the file stays)"#)
            // It writes a file on this computer: asked about every time, naming it (found in the
            // sixteenth review).
            .asks(),
        CommandSpec::new("account.stopImport", "Stop importing", "Folder pane › account menu", |s, v| {
            let how = match p::str(v, "how") {
                None | Some("cancel") => StopHow::Cancel,
                Some("pause") => StopHow::Pause,
                Some(h) => return Err(CmdError::Params(format!("`how` is \"cancel\" or \"pause\", not `{h}`"))),
            };
            let accounts: Vec<String> = if p::bool(v, "all").unwrap_or(false) {
                s.accounts.iter().map(|a| a.config.id.clone()).filter(|a| s.import_state(a).is_some_and(|st| st.live)).collect()
            } else {
                vec![account_param(s, v)?]
            };
            s.stop_import(&accounts, how)
        }).on_shown_account()
        .params(r#"{"account"?: string (default: the current one), "all"?: bool (every import), "how"?: "cancel" (kept, to go on when asked; the default) | "pause" (kept, to go on the next time MailCraft opens)}"#)
        .when(importing),
        CommandSpec::new("account.resumeImport", "Continue importing", "Folder pane › account menu", |s, v| {
            let account = account_param(s, v)?;
            s.resume_import(&account)
        }).on_shown_account()
        .params(r#"{"account"?: string} (an import stopped or interrupted goes on)"#),
        CommandSpec::new("account.restartImport", "Import again", "Folder pane › account menu", |s, v| {
            let account = account_param(s, v)?;
            s.restart_import(&account, p::str(v, "path"))
        }).on_shown_account()
        .params(r#"{"account"?: string, "path"?: string (default: the file it came from)} (what a stopped import brought in goes, and the file is read from the start)"#)
        // What's in the account goes, changes made here since too, whichever file is read (found
        // in the twenty-sixth review: asked about only with a `path`).
        .asks().asks_when(|_, v| p::str(v, "path").is_some()),
        CommandSpec::new("account.keepImported", "Keep what's imported", "Folder pane › account menu", |s, v| {
            let account = account_param(s, v)?;
            s.keep_imported(&account)
        }).on_shown_account()
        .params(r#"{"account"?: string} (a stopped import won't go on)"#),
        CommandSpec::new("account.importStatus", "Import status", "Status bar", |s, v| s.import_status(p::str(v, "account"))).agents_free(READS)
            .params(r#"{"account"?: string} (every import running or waiting, or that account's, with its report)"#),
        CommandSpec::new("dataFile.archive", "Clean up old items", "File › Info › Tools", |s, v| {
            let account = account_param(s, v)?;
            let path = p::req_str(v, "path")?.to_string();
            let before = p::i64(v, "before").ok_or_else(|| CmdError::Params("`before` (Unix seconds) is required".into()))?;
            s.archive_old(&account, p::str(v, "folder"), before, &path)
        }).on_shown_account()
        .leaves_body()
        .params(r#"{"path": string (the .pst file to archive to: made when it isn't there, added to when it is), "before": number (Unix seconds: mail received before then is archived), "account"?: string (default: the current one), "folder"?: string (that folder and those under it; default: all the account's folders, and its calendar items that ended before then and tasks completed before then)} (each old message goes into the folder of the same name in the file, and leaves the mailbox once it's there, as calendar items and tasks go into its Calendar and Tasks and leave the account; messages marked Do not AutoArchive stay; the file then shows in the folder list)"#)
        .when(archiving)
        .asks().ai_asks(),
        CommandSpec::new("autoArchive.set", "AutoArchive settings", "File › Options › Data files", |s, v| {
            let every = p::u64(v, "everyDays").map(|n| u32::try_from(n).unwrap_or(u32::MAX));
            let set = s.set_auto_archive(every, p::bool(v, "prompt"), p::bool(v, "show"), p::bool(v, "deleteExpired"), rule_change(v))?;
            // Saved: then every folder follows them, those with settings of their own too.
            if p::bool(v, "allFolders") == Some(true) {
                s.auto_archive_to_all()?;
            }
            Ok(set)
        })
        .leaves_body()
        .params(r#"{"everyDays"?: number (runs every so many days, up to 60; 0: never), "prompt"?: bool (asks first), "show"?: bool (the file shown in the folder list), "olderThan"?: number (1 to 999), "unit"?: "days"|"weeks"|"months", "delete"?: bool (deleted for good, not archived), "path"?: string (the .pst file it's archived to), "allFolders"?: bool (once saved, every folder follows them, those with settings of their own too), "deleteExpired"?: bool (as it runs, mail whose Expires has passed goes to Deleted Items; off at first)} (the default settings, for folders without their own, and for old calendar items and completed tasks)"#)
        .asks().asks_when(deletes_or_files),
        CommandSpec::new("autoArchive.folder", "Folder's AutoArchive settings", "Folder › Properties", |s, v| {
            let account = account_param(s, v)?;
            let folder = p::req_str(v, "folder")?.to_string();
            let mode = p::req_str(v, "archive")?.to_string();
            s.set_folder_archive(&account, &folder, &mode, rule_change(v))
        }).on_shown_account()
        .leaves_body()
        .params(r#"{"account"?: string, "folder": string, "archive": "off" (never archived) | "default" (the default settings) | "own" (these: from the default ones, or its own), "olderThan"?: number (1 to 999), "unit"?: "days"|"weeks"|"months", "delete"?: bool (deleted for good, not archived), "path"?: string (the .pst file it's archived to)}"#)
        .asks().asks_when(deletes_or_files),
        CommandSpec::new("autoArchive.applyToAll", "Apply these settings to all folders now", "File › Options › Data files › AutoArchive settings", |s, _| {
            s.auto_archive_to_all()
        })
        .leaves_body()
        .params(r#"{} (every folder follows the default settings)"#)
        .asks().asks_when(|s, _| s.prefs.auto_archive.rule.delete),
        CommandSpec::new("autoArchive.run", "Run AutoArchive now", "AutoArchive's question", |s, _| {
            let groups = s.auto_archive_now();
            Ok(json!({ "groups": groups }))
        })
        .leaves_body()
        .params(r#"{} (expired mail to Deleted Items when it's set to; each folder's old mail by its settings, a group at a time; old calendar items and completed tasks by the default settings; messages marked Do not AutoArchive stay)"#)
        .when(archiving)
        .asks().ai_asks(),
        CommandSpec::new("autoArchive.later", "Not now", "AutoArchive's question", |s, _| {
            s.auto_archive_later();
            Ok(json!({ "next": s.prefs.auto_archive.last_run.saturating_add(i64::from(s.prefs.auto_archive.every_days) * 86_400) }))
        })
        .leaves_body()
        .params(r#"{} (asked again once as many days have passed)"#),
        CommandSpec::new("dataFile.health", "Data file health", "File › Info › Mailbox settings", |s, v| {
            let account = account_param(s, v)?;
            s.data_file_health(&account)
        }).on_shown_account().leaves_body()
        .params(r#"{"account"?: string} (measures the account's data file; answers with what's known: its health, a compaction running, the last one's report)"#),
        CommandSpec::new("dataFile.compact", "Compact now", "File › Info › Mailbox settings", |s, v| {
            let account = account_param(s, v)?;
            let mode = match p::str(v, "mode") {
                None | Some("manual") => CompactMode::Manual,
                Some("close") => CompactMode::Close,
                Some(m) => return Err(CmdError::Params(format!("`mode` is \"manual\" or \"close\", not `{m}`"))),
            };
            s.compact_data_file(&account, mode)
        }).on_shown_account().leaves_body()
        .params(r#"{"account"?: string, "mode"?: "manual" (as long as it takes; the default) | "close" (MailCraft closing: only when that's short)} (makes the account's data file smaller: in place, or by a copy when it's big and kept raw by an earlier build)"#),
        toggle!("dataFile.compactOnClose", "Compact data files on close", "File › Options › Data files", compact_on_close, r#"{"on"?: bool (none: switch; on, a data file with room to give back is compacted as MailCraft closes when that's short)}"#).leaves_body(),
        CommandSpec::new("dataFile.cancelCompact", "Stop compacting", "Status bar", |s, v| {
            let account = account_param(s, v)?;
            s.cancel_compact(&account)
        }).on_shown_account().leaves_body()
        .params(r#"{"account"?: string} (stops where it can: compressing again or copying; the part that has the file to itself can't be stopped)"#)
        .when(compacting),
        CommandSpec::new("dataFile.idle", "MailCraft is idle", "Window", |s, v| {
            let seconds = p::u64(v, "seconds").ok_or_else(|| CmdError::Params("`seconds` (number) is required".into()))?;
            Ok(serde_json::json!({ "measuring": s.data_files_idle(seconds) }))
        }).leaves_body()
        .params(r#"{"seconds": number (since the user last did anything)} (the window calls it now and then: data files that need it are compacted, and the data folder backed up when it's due, when MailCraft is left alone)"#),
        CommandSpec::new("backup.now", "Back up now", "File › Open & Export", |s, v| {
            let folder = text_param(v, "folder")?;
            s.back_up_now(folder.as_deref())
        })
        .leaves_body()
        .params(r#"{"folder"?: string (the full path of a folder there already; default: the schedule's, which it becomes when there's none)} (a dated backup of the data folder and every data file, made inside the folder while MailCraft goes on working; older ones MailCraft made there past those kept are removed once it's made; passwords and keys aren't in it; locked with the password backup.lock keeps when backups are locked, else a plain copy)"#)
        .when(backup_free),
        CommandSpec::new("backup.stop", "Stop the backup", "Status bar", |s, _| s.stop_backup())
            .leaves_body()
            .params(r#"{} (nothing of the backup being made is left; the schedule's next waits an hour)"#)
            .when(backing_up),
        CommandSpec::new("backup.schedule", "Backup schedule", "File › Options › Data files", |s, v| {
            let change = backup_change(v)?;
            s.set_backup_schedule(change)
        })
        .leaves_body()
        .params(r#"{"every"?: "off" | "day" | "week", "keep"?: number (how many backups are kept, 1 to 30), "folder"?: string (the full path of the folder they go in; needed to turn them on)} (made when MailCraft is left alone, or anyway once a whole period late; this computer's own: a data folder brought from another has them off)"#)
        .when(backs_up),
        CommandSpec::new("backup.lock", "Lock backups with a password", "File › Options › Data files", |s, v| {
            let password = text_param(v, "password")?;
            s.lock_backups(password.as_deref())
        })
        .leaves_body()
        .params(r#"{"password"?: string (the password backups are locked with from now on, kept in the system's keychain; none: backups are made unlocked again, and the one kept is forgotten)} (every file of a locked backup, its names and its list are encrypted; restoring it asks for the password, which can't be recovered; backups made before stay as they were)"#)
        .when(backs_up)
        .asks().ai_asks(),
        CommandSpec::new("backup.status", "Backup status", "File › Open & Export", |s, _| Ok(s.backup_status()))
            .leaves_body()
            .params(r#"{} (whether backups are made here, the schedule, whether one is due or overdue, the one being made, how the last ended, the restore waiting for the next start and the folders restores set aside, setAside)"#),
        CommandSpec::new("backup.restore", "Restore a backup", "File › Options › Data files", |s, v| {
            let folder = text_param(v, "folder")?.ok_or_else(|| CmdError::Params("`folder` (the backup's folder) is required".into()))?;
            let password = text_param(v, "password")?;
            s.ask_restore(&folder, password.as_deref())
        })
        .leaves_body()
        .params(r#"{"folder": string (the full path of a backup's folder, the one with backup.json), "password"?: string (a locked backup's: kept in the system's keychain until it's restored)} (checked now, as mailcraft-cli restore checks it, and brought back the next time MailCraft starts, before anything opens: the data folder and data files' folder in use are set aside beside them, renamed with the date, removed only by backup.deleteSetAside; put back if it fails; one asked for before is replaced)"#)
        .when(backs_up),
        CommandSpec::new("backup.cancelRestore", "Cancel the restore", "File › Options › Data files", |s, _| s.cancel_restore())
            .leaves_body()
            .params(r#"{} (the restore asked for isn't done at the next start)"#)
            .when(backs_up),
        CommandSpec::new("backup.deleteSetAside", "Delete a folder set aside", "File › Options › Data files", |s, v| {
            let folder = text_param(v, "folder")?.ok_or_else(|| CmdError::Params("`folder` (one backup.status lists in setAside) is required".into()))?;
            s.delete_set_aside(&folder)
        })
        .leaves_body()
        .params(r#"{"folder": string (the full path of a folder a restore set aside, as backup.status lists them in setAside)} (deleted for good, with everything in it; refused for any folder MailCraft didn't set aside itself)"#)
        .when(backs_up)
        .asks().ai_asks(),
    ]
}

/// AutoArchive settings that leave old mail deleted for good (`delete`, or not said and a rule
/// set so already: its schedule or question changed), archived to a file named, or archived
/// without its question, on a schedule (issue #281): what an agent sets so is asked about first,
/// as the archiving it leads to runs on its own later. So is expired mail moved to Deleted Items
/// as it runs. A folder set never to be archived isn't.
fn deletes_or_files(s: &Session, v: &Value) -> bool {
    let a = &s.prefs.auto_archive;
    let deleting = || a.rule.delete || a.folders.iter().any(|f| f.rule.as_ref().is_some_and(|r| r.delete));
    let unasked = !p::bool(v, "prompt").unwrap_or(a.prompt) && p::u64(v, "everyDays").unwrap_or(u64::from(a.every_days)) > 0;
    let expiring = p::bool(v, "deleteExpired") == Some(true);
    p::str(v, "archive") != Some("off") && (p::bool(v, "delete").unwrap_or_else(deleting) || p::str(v, "path").is_some() || unasked || expiring)
}
