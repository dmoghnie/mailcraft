//! Linux's and the BSDs' work in the background: a systemd user unit,
//! `~/.config/systemd/user/<LABEL>.service`, part of the graphical session (its D-Bus
//! notifications and Secret Service are there), started again only after a crash, at most once a
//! minute. `systemctl --user enable --now` turns it on, `disable --now` off.
//!
//! systemd reads `ExecStart` its own way, not as a shell or a desktop entry does (sign-in's
//! `exec` quoting doesn't fit): each argument double-quoted, its `\` and `"` escaped with `\`,
//! `%` written `%%` (specifiers) and `$` written `$$` (variables).

use std::path::{Path, PathBuf};

#[cfg(all(unix, not(target_os = "macos")))]
use super::Started;
use super::{Entry, LABEL};

/// The unit's file name.
pub(super) fn file_name() -> String {
    format!("{LABEL}.service")
}

/// One argument as `ExecStart` reads it.
fn quoted(arg: &str) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The unit's `ExecStart` line for `entry`: `None` when it can't be written.
pub(super) fn exec_start(entry: &Entry) -> Option<String> {
    let line: Vec<String> = entry.command_line()?.iter().map(|a| quoted(a)).collect();
    Some(format!("ExecStart={}", line.join(" ")))
}

/// The unit for `entry`.
pub(super) fn unit(entry: &Entry) -> Option<String> {
    Some(format!(
        "[Unit]\nDescription=MailCraft's work in the background\nPartOf=graphical-session.target\nAfter=graphical-session.target\n\n[Service]\n{}\nRestart=on-abnormal\nRestartSec=60\n\n[Install]\nWantedBy=graphical-session.target\n",
        exec_start(entry)?
    ))
}

/// Whether the unit in the folder `units` starts `entry`.
pub(super) fn on_in(units: &Path, entry: &Entry) -> bool {
    let Some(wanted) = exec_start(entry) else { return false };
    std::fs::read_to_string(units.join(file_name())).is_ok_and(|u| u.lines().any(|l| l.trim() == wanted))
}

/// The unit written in `units` for `entry`, or taken away (none there is fine).
pub(super) fn set_in(units: &Path, entry: &Entry, on: bool) -> Result<PathBuf, String> {
    let path = units.join(file_name());
    if !on {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
            _ => Ok(path),
        };
    }
    let unit = unit(entry).ok_or_else(|| "MailCraft's program or data folder can't be named in a systemd unit".to_string())?;
    std::fs::create_dir_all(units).map_err(|e| format!("{}: {e}", units.display()))?;
    std::fs::write(&path, unit).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// The person's own systemd units' folder (`XDG_CONFIG_HOME`, else `~/.config`).
#[cfg(all(unix, not(target_os = "macos")))]
fn units() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config"))).map(|c| c.join("systemd").join("user"))
}

/// `systemctl --user` run with `args`: what went wrong when it failed.
#[cfg(all(unix, not(target_os = "macos")))]
fn systemctl(args: &[&str]) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let status = Command::new("systemctl").arg("--user").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("systemctl ended with {s}")),
        Err(e) => Err(format!("systemctl: {e}")),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn on(entry: &Entry) -> bool {
    units().is_some_and(|u| on_in(&u, entry))
}

/// The desktop's own switch is systemd's: read with the unit itself.
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn allowed() -> Option<bool> {
    Some(true)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn set(entry: &Entry, on: bool) -> Result<Started, String> {
    let units = units().ok_or_else(|| "there's no settings folder (HOME isn't set)".to_string())?;
    let name = file_name();
    if !on {
        if let Err(e) = systemctl(&["disable", "--now", name.as_str()]) {
            log::info!("background work: nothing to let go ({e})");
        }
        set_in(&units, entry, false)?;
        let _ = systemctl(&["daemon-reload"]);
        return Ok(Started::Stopped);
    }
    set_in(&units, entry, true)?;
    let started = systemctl(&["daemon-reload"]).and_then(|()| systemctl(&["enable", "--now", name.as_str()]));
    Ok(match started {
        Ok(()) => Started::Now,
        Err(why) => Started::AtNextSignIn(why),
    })
}
