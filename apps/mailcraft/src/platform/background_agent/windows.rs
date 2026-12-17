//! Windows' work in the background: a value under the user's `Run` key, as starting at sign-in
//! has (`sign_in.rs`), under a name of its own, holding the program and its arguments. Windows'
//! startup settings can turn it off there as they can MailCraft's own.

use super::Entry;
#[cfg(windows)]
use super::{Started, sign_in};

/// The value's name.
#[cfg(windows)]
const NAME: &str = "MailCraft background";

/// One argument as Windows reads a command line: quoted when it has a space in it (or is empty,
/// or a path), a quote's backslashes before it doubled. A Windows path can't hold a `"`: one that
/// does can't be named (`None`).
fn quoted(arg: &str, always: bool) -> Option<String> {
    if arg.contains('"') {
        return None;
    }
    if !always && !arg.is_empty() && !arg.contains([' ', '\t']) {
        return Some(arg.to_string());
    }
    // The closing quote would be escaped by backslashes ending the argument: they're doubled.
    let ending = arg.len().saturating_sub(arg.trim_end_matches('\\').len());
    Some(format!("\"{arg}{}\"", "\\".repeat(ending)))
}

/// The command the value holds for `entry`: the program and the data folder quoted, the options
/// as they are.
pub(super) fn command(entry: &Entry) -> Option<String> {
    let line = entry.command_line()?;
    let quoted: Option<Vec<String>> = line.iter().enumerate().map(|(i, a)| quoted(a, i == 0 || i == 3)).collect();
    Some(quoted?.join(" "))
}

#[cfg(windows)]
pub(super) fn on(entry: &Entry) -> bool {
    command(entry).is_some_and(|c| sign_in::system::on_command(NAME, &c))
}

/// Windows' startup settings are read with the value itself.
#[cfg(windows)]
pub(super) fn allowed() -> Option<bool> {
    Some(true)
}

/// The value written or taken away: Windows starts it at the next sign-in.
#[cfg(windows)]
pub(super) fn set(entry: &Entry, on: bool) -> Result<Started, String> {
    let command = command(entry).ok_or_else(|| "MailCraft's program or data folder can't be named in the Run key".to_string())?;
    sign_in::system::set_command(NAME, &command, on)?;
    Ok(if on { Started::AtNextSignIn("Windows starts it as you sign in".into()) } else { Started::Stopped })
}
