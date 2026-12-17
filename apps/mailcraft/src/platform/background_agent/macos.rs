//! A Mac's launch agent for work in the background: `~/Library/LaunchAgents/<LABEL>.plist`,
//! loaded with `launchctl bootstrap gui/<uid>` as it's turned on (macOS says in a notification
//! that MailCraft added a background item) and let go with `bootout`.
//!
//! The agent is started again only when it crashed (`KeepAlive` `Crashed`), at most once a minute:
//! an exit after a quit, or a program moved or deleted, never starts it round and round. It runs
//! as a background process (the system may slow its timers and disk use), only in the person's
//! own graphical session (`Aqua`: no keychain or notifications over SSH), and Login Items show it
//! under MailCraft's name and icon (`AssociatedBundleIdentifiers`).

use std::path::{Path, PathBuf};

use super::{Entry, LABEL};
#[cfg(target_os = "macos")]
use super::{Started, sign_in};

/// How long, in seconds, launchd waits for the agent to end once told to (signing out) before it
/// kills it: what the work in the background lets go within (`background/run.rs`'s `LET_GO_BY`).
pub(crate) const EXIT_TIME_OUT: u64 = 30;
/// MailCraft's bundle id, which Login Items name the agent by.
const BUNDLE: &str = "io.github.zidan44.MailCraft";
/// The system's launchd tool.
#[cfg(target_os = "macos")]
const LAUNCHCTL: &str = "/bin/launchctl";
/// The longest part of launchctl's complaint said.
#[cfg(target_os = "macos")]
const MOST_SAID: usize = 200;

/// The agent's file name.
pub(super) fn file_name() -> String {
    format!("{LABEL}.plist")
}

/// The agent's `ProgramArguments`, as written: `None` when the entry can't be written.
pub(super) fn arguments(entry: &Entry) -> Option<String> {
    let strings: String = entry.command_line()?.iter().map(|a| format!("\t\t<string>{}</string>\n", super::sign_in::xml(Path::new(a)))).collect();
    Some(format!("\t<key>ProgramArguments</key>\n\t<array>\n{strings}\t</array>\n"))
}

/// The launch agent for `entry`.
pub(super) fn agent(entry: &Entry) -> Option<String> {
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{LABEL}</string>\n{}\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>KeepAlive</key>\n\t<dict>\n\t\t<key>Crashed</key>\n\t\t<true/>\n\t</dict>\n\t<key>ThrottleInterval</key>\n\t<integer>60</integer>\n\t<key>ProcessType</key>\n\t<string>Background</string>\n\t<key>LowPriorityBackgroundIO</key>\n\t<true/>\n\t<key>LimitLoadToSessionType</key>\n\t<string>Aqua</string>\n\t<key>ExitTimeOut</key>\n\t<integer>{EXIT_TIME_OUT}</integer>\n\t<key>AssociatedBundleIdentifiers</key>\n\t<array>\n\t\t<string>{BUNDLE}</string>\n\t</array>\n</dict>\n</plist>\n",
        arguments(entry)?
    ))
}

/// Whether the agent in the folder `agents` starts `entry` (this copy, on this data folder).
pub(super) fn on_in(agents: &Path, entry: &Entry) -> bool {
    let Some(wanted) = arguments(entry) else { return false };
    std::fs::read_to_string(agents.join(file_name())).is_ok_and(|p| p.contains(&wanted))
}

/// The agent written in `agents` for `entry`, or taken away (none there is fine): its file.
pub(super) fn set_in(agents: &Path, entry: &Entry, on: bool) -> Result<PathBuf, String> {
    let path = agents.join(file_name());
    if !on {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
            _ => Ok(path),
        };
    }
    let agent = agent(entry).ok_or_else(|| "MailCraft's program or data folder can't be named in a launch agent".to_string())?;
    std::fs::create_dir_all(agents).map_err(|e| format!("{}: {e}", agents.display()))?;
    std::fs::write(&path, agent).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// `launchctl`'s arguments to load the agent at `plist` in the person's session.
pub(super) fn bootstrap(uid: u32, plist: &Path) -> Vec<std::ffi::OsString> {
    vec!["bootstrap".into(), format!("gui/{uid}").into(), plist.as_os_str().to_os_string()]
}

/// `launchctl`'s arguments to let the agent go (it's stopped if it runs).
pub(super) fn bootout(uid: u32) -> Vec<std::ffi::OsString> {
    vec!["bootout".into(), format!("gui/{uid}/{LABEL}").into()]
}

/// The person's own launch agents' folder.
#[cfg(target_os = "macos")]
fn agents() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()).map(|h| h.join("Library").join("LaunchAgents"))
}

/// The person's user id, from their home folder's owner (no system call needs `unsafe`).
#[cfg(target_os = "macos")]
fn uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute())?;
    std::fs::metadata(home).ok().map(|m| m.uid())
}

/// `launchctl` run with `args`: what it complained of when it failed.
#[cfg(target_os = "macos")]
fn launchctl(args: &[std::ffi::OsString]) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let out =
        Command::new(LAUNCHCTL).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said: String = said.lines().next().unwrap_or_default().chars().take(MOST_SAID).collect();
    Err(if said.trim().is_empty() { format!("launchctl ended with {}", out.status) } else { said })
}

#[cfg(target_os = "macos")]
pub(super) fn on(entry: &Entry) -> bool {
    agents().is_some_and(|a| on_in(&a, entry))
}

#[cfg(target_os = "macos")]
pub(super) fn allowed() -> Option<bool> {
    sign_in::system::login_items_allow(&agents()?.join(file_name()))
}

/// The agent written and loaded, or let go and taken away.
#[cfg(target_os = "macos")]
pub(super) fn set(entry: &Entry, on: bool) -> Result<Started, String> {
    let agents = agents().ok_or_else(|| "there's no home folder (HOME isn't set)".to_string())?;
    let uid = uid();
    // One loaded before (another copy's, or this one's before a move) goes first: launchd
    // refuses to load a label it has.
    if let Some(uid) = uid
        && let Err(e) = launchctl(&bootout(uid))
    {
        log::info!("background work: nothing to let go ({e})");
    }
    let plist = set_in(&agents, entry, on)?;
    if !on {
        return Ok(Started::Stopped);
    }
    let Some(uid) = uid else { return Ok(Started::AtNextSignIn("the user id can't be told".into())) };
    Ok(match launchctl(&bootstrap(uid, &plist)) {
        Ok(()) => Started::Now,
        Err(why) => {
            log::warn!("background work: not started now ({why})");
            Started::AtNextSignIn(why)
        }
    })
}
