//! Work in the background as the person signs in (design H): the system starts MailCraft's own
//! program with `--background` once they sign in, and it checks mail and runs automations with
//! the window closed. Turned on only by the person (File › Options, or `mailcraft --background
//! on` in a terminal), and removable the same ways; nothing runs anywhere but this computer.
//!
//! Each system's way for an app of the user's own, none needing an administrator:
//! - a Mac: a launch agent in `~/Library/LaunchAgents`, loaded at once with `launchctl
//!   bootstrap` and let go with `bootout` (`macos.rs`); Login Items can turn it off, where only the
//!   person can allow it again (`sign_in/login_items.rs`);
//! - Linux and the BSDs: a systemd user unit, part of the graphical session for its
//!   notifications and Secret Service (`linux.rs`);
//! - Windows: a value under the user's `Run` key (`windows.rs`).
//!
//! Only the Mac's is offered yet: Linux's and Windows' are written and checked as text, for when
//! their notifications and the background process are ready there. Not offered where it would
//! outlive the copy or couldn't keep to one writer: a portable copy, the sample mailbox, Flatpak
//! and Snap, or a data folder whose file system can't lock files
//! (`mailcraft_net::instance::presence`).

use std::path::{Path, PathBuf};

use mailcraft_net::instance::presence;

use super::sign_in;

#[cfg(any(all(unix, not(target_os = "macos")), test))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
pub(crate) mod opening;
pub(crate) mod proposals;
pub(crate) mod status;
#[cfg(test)]
mod tests;
#[cfg(any(windows, test))]
mod windows;

#[cfg(all(unix, not(target_os = "macos")))]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

#[cfg(test)]
pub(crate) use macos::EXIT_TIME_OUT;

/// The argument the system starts MailCraft with for work in the background.
pub(crate) const ARGUMENT: &str = "--background";
/// The entry's label and file name: MailCraft's bundle id, and what it's for.
pub(crate) const LABEL: &str = "io.github.zidan44.MailCraft.background";
/// Where it's offered yet: a Mac.
const SYSTEM_READY: bool = cfg!(target_os = "macos");
/// Whether this build has the background process itself (`background.rs`). Without it, turning
/// it on would install an entry whose start ends at once, and say it works when it doesn't: it
/// wasn't offered.
const RUNNER_BUILT: bool = true;

/// What the system starts: this program with [`ARGUMENT`], and the data folder when it was
/// chosen at start (`--data`, `MAILCRAFT_DATA`: the system's start has neither).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    program: PathBuf,
    data: Option<PathBuf>,
}

impl Entry {
    pub(crate) fn new(program: PathBuf, data: Option<PathBuf>) -> Entry {
        Entry { program, data }
    }

    /// The program and its arguments, as text: `None` when one of them can't be (not Unicode,
    /// or with a line break or another control character in it).
    pub(crate) fn command_line(&self) -> Option<Vec<String>> {
        let text = |p: &Path| p.to_str().filter(|t| !t.is_empty() && !t.chars().any(char::is_control)).map(str::to_string);
        let mut line = vec![text(&self.program)?, ARGUMENT.to_string()];
        if let Some(data) = &self.data {
            line.push("--data".to_string());
            line.push(text(data)?);
        }
        Some(line)
    }
}

/// How turning it on or off went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Started {
    /// Written, and started now.
    Now,
    /// Written; the system starts it at the next sign-in (why it didn't start now).
    AtNextSignIn(String),
    /// Stopped, and taken away.
    Stopped,
}

/// What a start knows of where it runs.
pub(crate) struct Place<'a> {
    pub(crate) portable: bool,
    pub(crate) sample: bool,
    /// The data folder.
    pub(crate) root: Option<&'a Path>,
    /// The data folder was chosen at start.
    pub(crate) chosen: bool,
}

impl Place<'_> {
    /// Why work in the background isn't offered here; `None` when it is.
    pub(crate) fn not_offered(&self) -> Option<&'static str> {
        if !RUNNER_BUILT {
            return Some("work in the background isn't part of this build yet");
        }
        self.not_offered_here()
    }

    /// Why this copy and data folder can't have work in the background, once a build has it.
    fn not_offered_here(&self) -> Option<&'static str> {
        if !SYSTEM_READY {
            Some("it isn't offered on this system yet")
        } else if self.portable {
            Some("a portable copy leaves nothing on the computer")
        } else if self.sample {
            Some("the sample mailbox has nothing to check")
        } else if sign_in::sandboxed() {
            Some("a Flatpak or Snap starts apps through its own portal")
        } else if sign_in::program().is_none() {
            Some("MailCraft's own program file can't be found")
        } else if !self.root.is_some_and(presence::locks_work) {
            Some("the data folder's file system can't lock files, so the window and the background couldn't take turns")
        } else {
            None
        }
    }

    /// The entry for this copy and data folder.
    pub(crate) fn entry(&self) -> Option<Entry> {
        Some(Entry::new(sign_in::program()?, self.chosen_data()?))
    }

    /// The data folder the entry names: the one chosen at start, made absolute (the system
    /// starts the entry in another folder than the terminal's, where `--data mail` is another
    /// folder); `None` within when none was chosen, and `None` when it can't be made absolute.
    fn chosen_data(&self) -> Option<Option<PathBuf>> {
        match self.root.filter(|_| self.chosen) {
            Some(root) => std::path::absolute(root).ok().map(Some),
            None => Some(None),
        }
    }
}

/// What the window knows of work in the background where it runs, and what the system's own
/// settings say of the entry, asked off the UI thread as starting at sign-in's are. Not offered
/// by default: only the window offers the switch (the background process, and tests, don't).
#[derive(Clone, Default)]
pub(crate) struct Here {
    pub(crate) offered: bool,
    pub(crate) sample: bool,
    /// The data folder was chosen at start.
    pub(crate) chosen: bool,
    pub(crate) looked: sign_in::Looked,
}

impl Here {
    fn place<'a>(&self, portable: bool, root: Option<&'a Path>) -> Place<'a> {
        Place { portable, sample: self.sample, root, chosen: self.chosen }
    }

    /// Whether this copy works in the background on `root`, as the system has it: none where
    /// it isn't offered.
    pub(crate) fn work(&self, portable: bool, root: Option<&Path>) -> Option<mailcraft_ui_egui::AtSignIn> {
        let place = self.place(portable, root);
        if !self.offered || place.not_offered().is_some() {
            return None;
        }
        let entry = place.entry()?;
        Some(self.looked.entry(on(&entry), allowed))
    }

    /// Work in the background on `root` turned on or off, then asked about again.
    pub(crate) fn set(&self, portable: bool, root: Option<&Path>, on: bool) -> Result<(), String> {
        let place = self.place(portable, root);
        if on && let Some(why) = place.not_offered() {
            return Err(why.to_string());
        }
        let (Some(entry), Some(root)) = (place.entry(), root) else { return Err("MailCraft's own program file can't be found".into()) };
        let done = set(&entry, root, on);
        self.looked.again();
        match done? {
            Started::AtNextSignIn(why) => log::info!("background work: on from the next sign-in ({why})"),
            started => log::info!("background work: {started:?}"),
        }
        Ok(())
    }

    /// What work in the background on `root` said it's doing.
    pub(crate) fn shown(&self, root: Option<&Path>) -> Option<mailcraft_ui_egui::BackgroundShown> {
        let status = status::read(root.filter(|_| self.offered)?)?;
        Some(match status.mode {
            status::Mode::Waiting => mailcraft_ui_egui::BackgroundShown::Waiting { last: status.last_pass },
            status::Mode::Working => mailcraft_ui_egui::BackgroundShown::Working { since: status.since },
        })
    }
}

/// Whether the system's entry starts this copy on this data folder.
pub(crate) fn on(entry: &Entry) -> bool {
    system::on(entry)
}

/// Whether the system's own settings allow the entry (a Mac's Login Items): none when that can't
/// be told. Slow on a Mac: ask it off the UI thread.
pub(crate) fn allowed() -> Option<bool> {
    system::allowed()
}

/// Work in the background turned on (the entry written and started) or off: the process running
/// on `root` is asked to end first, then the system lets the entry go and it's taken away.
pub(crate) fn set(entry: &Entry, root: &Path, on: bool) -> Result<Started, String> {
    if !on {
        match presence::ask_to_quit(root) {
            Ok(answer) => log::info!("background work asked to end: {answer:?}"),
            Err(e) => log::info!("background work not reached to end it ({e})"),
        }
    }
    system::set(entry, on)
}

/// The word after [`ARGUMENT`] in a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    /// None: the system's start, to work in the background.
    Run,
    On,
    Off,
    Status,
}

/// How MailCraft was started for work in the background: `None` when it wasn't.
pub(crate) fn asked(args: &[String]) -> Option<Word> {
    let at = args.iter().position(|a| a == ARGUMENT)?;
    Some(match args.get(at.saturating_add(1)).map(String::as_str) {
        Some("on") => Word::On,
        Some("off") => Word::Off,
        Some("status") => Word::Status,
        _ => Word::Run,
    })
}

/// `mailcraft --background on|off|status` answered for the terminal: what to say, and whether
/// it went as asked.
pub(crate) fn terminal(word: Word, place: &Place) -> (String, bool) {
    let not_offered = place.not_offered();
    let entry = place.entry();
    match (word, place.root, entry) {
        // The system's start works (`background::main`), and isn't answered here.
        (Word::Run, _, _) => ("work in the background is started by the system".to_string(), true),
        (_, None, _) => ("there's no data folder (the system names no place for it)".to_string(), false),
        (_, _, None) => ("MailCraft's own program file can't be found".to_string(), false),
        (Word::Status, Some(root), Some(entry)) => (status(&entry, root, not_offered), true),
        (Word::On, _, _) if not_offered.is_some() => (format!("not turned on: {}", not_offered.unwrap_or_default()), false),
        (Word::On | Word::Off, Some(root), Some(entry)) => match set(&entry, root, word == Word::On) {
            Ok(Started::Now) => ("on: working in the background now, and from each sign-in".to_string(), true),
            Ok(Started::AtNextSignIn(why)) => (format!("on: works in the background from the next sign-in ({why})"), true),
            Ok(Started::Stopped) => ("off: nothing works in the background".to_string(), true),
            Err(why) => (format!("not turned {}: {why}", if word == Word::On { "on" } else { "off" }), false),
        },
    }
}

/// What `status` says: on or off, what the system's settings say, and whether it works now.
fn status(entry: &Entry, root: &Path, not_offered: Option<&str>) -> String {
    let on = on(entry);
    let mut lines = vec![match (on, not_offered) {
        (true, _) => "work in the background: on".to_string(),
        (false, None) => "work in the background: off".to_string(),
        (false, Some(why)) => format!("work in the background: off, and not offered here ({why})"),
    }];
    if on {
        lines.push(
            match allowed() {
                Some(true) => "the system allows it",
                Some(false) => "the system's settings turn it off (System Settings › General › Login Items)",
                None => "whether the system's settings allow it can't be told",
            }
            .to_string(),
        );
    }
    lines.push(if presence::background_held(root) { "working now" } else { "not working now" }.to_string());
    lines.join("\n")
}
