//! MailCraft's window started from work in the background (design H): a notification clicked,
//! its Open pressed, or something only the window can do. The window is a program of its own,
//! never a child the background process waits on: on a Mac from inside the app, LaunchServices
//! starts a new copy of MailCraft (`open -n`, as the background process is that app too, and
//! `open` alone would only bring it forward); elsewhere the program itself, in a process group of
//! its own, so the system ending the background's leaves it be. It's started on the same data
//! folder (`--data` when one was chosen), with what to show as its `--cmd`, and takes the data
//! folder over as any window starting does.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use mailcraft_engine::model::MessageKey;
use mailcraft_ui_egui::Opens;

/// The system's tool that starts an app on a Mac.
const OPEN: &str = "/usr/bin/open";

/// How the window is started from here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Opening {
    /// This program.
    pub(crate) exe: PathBuf,
    /// The data folder, when it was chosen at start (the window then needs it named).
    pub(crate) data: Option<PathBuf>,
}

/// The `.app` folder `exe` runs from (`….app/Contents/MacOS/<exe>`), if it does.
fn bundle_of(exe: &Path) -> Option<&Path> {
    let macos = exe.parent().filter(|p| p.file_name().is_some_and(|n| n == "MacOS"))?;
    let contents = macos.parent().filter(|p| p.file_name().is_some_and(|n| n == "Contents"))?;
    contents.parent().filter(|app| app.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")))
}

/// The `--cmd` that shows `opens` in the window that starts: none for the window as it is.
fn command_for(opens: &Opens) -> Option<String> {
    match opens {
        Opens::Window => None,
        Opens::Message(key) => Some(format!("message.reveal={}", serde_json::json!({"key": MessageKey::to_id(key)}))),
        Opens::Reply(key) => Some(format!("ui.reply={}", serde_json::json!({"key": MessageKey::to_id(key)}))),
        Opens::Chat(chat) => Some(format!("ui.openChat={}", serde_json::json!({"chat": chat}))),
        Opens::Proposed { chat, calls } => Some(format!("ui.openChat={}", serde_json::json!({"chat": chat, "calls": calls}))),
        Opens::Loop(id) => Some(format!("ui.openLoop={}", serde_json::json!({"loop": id}))),
    }
}

impl Opening {
    /// The window's own arguments: the data folder, then what to show.
    fn arguments(&self, opens: &Opens) -> Vec<OsString> {
        let mut args = Vec::new();
        if let Some(data) = &self.data {
            args.extend([OsString::from("--data"), data.clone().into_os_string()]);
        }
        if let Some(cmd) = command_for(opens) {
            args.extend([OsString::from("--cmd"), OsString::from(cmd)]);
        }
        args
    }

    /// The command that starts the window at `opens`: `bundle` says whether a Mac's app starts it
    /// (the program elsewhere, and a program outside an app on a Mac too).
    pub(crate) fn command(&self, opens: &Opens, bundle: bool) -> Command {
        let args = self.arguments(opens);
        match bundle_of(&self.exe).filter(|_| bundle) {
            Some(app) => {
                let mut c = Command::new(OPEN);
                c.arg("-n").arg(app);
                if !args.is_empty() {
                    c.arg("--args").args(args);
                }
                c
            }
            None => {
                let mut c = Command::new(&self.exe);
                c.args(args);
                c
            }
        }
    }

    /// The window started at `opens`, on its own.
    pub(crate) fn open(&self, opens: &Opens) -> std::io::Result<()> {
        let mut c = self.command(opens, cfg!(target_os = "macos"));
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            c.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        let mut child = c.spawn()?;
        // Waited for on a thread of its own, so it isn't left a zombie (`open` ends at once;
        // the program itself once the window closes, unless this process ended first).
        let waited = std::thread::Builder::new().name("window started".into()).spawn(move || child.wait());
        if let Err(e) = waited {
            log::debug!("the window started isn't waited for ({e})");
        }
        log::info!("background work: MailCraft's window started");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(c: &Command) -> (OsString, Vec<OsString>) {
        (c.get_program().to_os_string(), c.get_args().map(OsString::from).collect())
    }

    fn args(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    /// The window started from inside the app by a new copy of it, at each place a notification
    /// opens: the message, its answer, the chat, an open loop, or the window as it is; on the chosen
    /// data folder.
    #[test]
    fn the_window_starts_at_what_the_notification_was_about() {
        let o = Opening { exe: PathBuf::from("/Applications/MailCraft.app/Contents/MacOS/mailcraft"), data: Some(PathBuf::from("/Users/a/Mail")) };
        let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 7, uid: 42 };
        let (program, got) = shown(&o.command(&Opens::Message(key.clone()), true));
        assert!(program.to_string_lossy().ends_with("open"), "{program:?}");
        let reveal = format!("message.reveal={{\"key\":\"{}\"}}", key.to_id());
        assert_eq!(got, args(&["-n", "/Applications/MailCraft.app", "--args", "--data", "/Users/a/Mail", "--cmd", &reveal]));
        let (_, got) = shown(&o.command(&Opens::Chat("c\"1".into()), true));
        assert_eq!(got, args(&["-n", "/Applications/MailCraft.app", "--args", "--data", "/Users/a/Mail", "--cmd", r#"ui.openChat={"chat":"c\"1"}"#]));
        let (_, got) = shown(&o.command(&Opens::Loop("l0000000001".into()), true));
        assert_eq!(
            got,
            args(&["-n", "/Applications/MailCraft.app", "--args", "--data", "/Users/a/Mail", "--cmd", r#"ui.openLoop={"loop":"l0000000001"}"#])
        );
        let (_, got) = shown(&o.command(&Opens::Reply(key.clone()), true));
        let reply = format!("ui.reply={{\"key\":\"{}\"}}", key.to_id());
        assert_eq!(
            got,
            args(&["-n", "/Applications/MailCraft.app", "--args", "--data", "/Users/a/Mail", "--cmd", &reply]),
            "Reply: its answer written"
        );
        let (_, got) = shown(&o.command(&Opens::Loop("l0000000001".into()), true));
        let at_loop = r#"ui.openLoop={"loop":"l0000000001"}"#;
        assert_eq!(
            got,
            args(&["-n", "/Applications/MailCraft.app", "--args", "--data", "/Users/a/Mail", "--cmd", at_loop]),
            "Open loops, at the loop"
        );
        let mine = Opening { data: None, ..o.clone() };
        assert_eq!(shown(&mine.command(&Opens::Window, true)).1, args(&["-n", "/Applications/MailCraft.app"]), "nothing more");
    }

    /// A program outside an app (`cargo run`, Linux, Windows) is started itself.
    #[test]
    fn a_program_outside_an_app_is_started_itself() {
        let o = Opening { exe: PathBuf::from("/home/a/bin/mailcraft"), data: None };
        assert_eq!(
            shown(&o.command(&Opens::Chat("c1".into()), true)),
            (OsString::from("/home/a/bin/mailcraft"), args(&["--cmd", r#"ui.openChat={"chat":"c1"}"#]))
        );
        let app = Opening { exe: PathBuf::from("/Applications/MailCraft.app/Contents/MacOS/mailcraft"), data: None };
        assert_eq!(shown(&app.command(&Opens::Window, false)).0, OsString::from("/Applications/MailCraft.app/Contents/MacOS/mailcraft"), "not a Mac");
        for not_app in ["/x/Contents/MacOS/mailcraft", "/x/MailCraft.app/MacOS/mailcraft", "mailcraft", ""] {
            assert_eq!(bundle_of(Path::new(not_app)), None, "{not_app}");
        }
    }
}
