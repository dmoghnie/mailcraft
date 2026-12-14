//! MailCraft started for an AI agent (gap 16). A tool only the open window has (running a
//! command above all) asked with MailCraft closed starts it minimised (`--minimised`: behind the
//! window the person is using, the keyboard left where it is), on the same data folder, and the
//! call waits until its window lets agents in; then it goes there as any other, and the window
//! asks the person about a command as it always does. Nothing runs without the window: one that
//! doesn't let agents in within [`START_WAIT`] fails the call, nothing run.
//!
//! MailCraft is started only for an agent its settings let in, and never a second time on a data
//! folder a window has open (its single-instance socket answers): that one is waited for, as it
//! may be opening still. craft-control's launcher starts a Craft app as it is (`open -a`, or
//! Explorer on Windows), with no options, so it couldn't start MailCraft minimised: MailCraft's
//! own is here.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a call waits for MailCraft's window to let agents in, once it's started: opening a
/// big data file can take a while, and MCP clients give a tool call little more.
pub(crate) const START_WAIT: Duration = Duration::from_secs(60);
/// How often the window's connection file is looked for meanwhile.
const POLL: Duration = Duration::from_millis(250);

/// Starts MailCraft (tests start none).
pub(crate) trait Launcher: Send {
    fn start(&self) -> Result<(), String>;
}

/// How MailCraft is started for agents, and how long a call waits for its window.
pub(crate) struct Starting {
    pub(crate) launcher: Box<dyn Launcher>,
    pub(crate) wait: Duration,
    pub(crate) poll: Duration,
}

impl Starting {
    pub(crate) fn new(launcher: Box<dyn Launcher>) -> Starting {
        Starting { launcher, wait: START_WAIT, poll: POLL }
    }
}

/// The `--data` MailCraft is started with for an agent, so that it opens the CLI's data folder
/// `root`: given whole wherever the CLI was told it, by `--data` (`given`) or `MAILCRAFT_DATA`
/// (`env`), as a Mac's `open` starts MailCraft elsewhere than here and without this environment;
/// none where both find it by themselves (the usual place, or a portable copy's marker beside
/// them).
pub(crate) fn data_option(root: &Path, given: bool, env: bool) -> Vec<OsString> {
    if !given && !env {
        return Vec::new();
    }
    let whole = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    vec![OsString::from("--data"), whole.into_os_string()]
}

/// MailCraft as this install has it: the program, its arguments, and whether the program is a
/// helper that ends once MailCraft is on its way (macOS's `open`), whose answer says whether it
/// could be.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SystemLauncher {
    program: PathBuf,
    args: Vec<OsString>,
    helper: bool,
}

impl SystemLauncher {
    /// MailCraft beside this `mailcraft-cli`, started with `data` ([`data_option`]'s): `None`
    /// where this install can't start it (inside a Flatpak, or no MailCraft found).
    pub(crate) fn here(data: &[OsString]) -> Option<SystemLauncher> {
        let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let cli = std::env::current_exe().ok()?;
        let cli = std::fs::canonicalize(&cli).unwrap_or(cli);
        let install = Install {
            flatpak: env("FLATPAK_ID").is_some(),
            appimage: env("APPIMAGE"),
            appdir: env("APPDIR").map(|d| std::fs::canonicalize(&d).unwrap_or_else(|_| PathBuf::from(d))),
        };
        plan(&cli, data, &install, &|p| p.is_file())
    }
}

impl Launcher for SystemLauncher {
    fn start(&self) -> Result<(), String> {
        use std::process::{Command, Stdio};
        let mut c = Command::new(&self.program);
        // Its standard streams aren't the CLI's, which carry the MCP protocol.
        c.args(&self.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if self.helper {
            let done = c.status().map_err(|e| e.to_string())?;
            return if done.success() { Ok(()) } else { Err("MailCraft isn't installed where macOS looks for apps".into()) };
        }
        detach(&mut c);
        let mut child = c.spawn().map_err(|e| e.to_string())?;
        // Reaped once it ends, rather than left a zombie until the MCP client ends this CLI.
        let _ = std::thread::Builder::new().name("mailcraft-start".into()).spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// What [`plan`] needs to know of the install, from the environment.
#[derive(Debug, Default)]
struct Install {
    /// Inside a Flatpak (`FLATPAK_ID`).
    flatpak: bool,
    /// The AppImage this CLI may be running from (`APPIMAGE`), and its mount point (`APPDIR`).
    appimage: Option<OsString>,
    appdir: Option<PathBuf>,
}

/// The program names MailCraft has beside the CLI: its own, and the Mac app bundle's.
const APP_NAMES: [&str; 2] = ["mailcraft", "MailCraft"];

/// How MailCraft is started from the CLI at `cli`, with `data` after `--minimised`.
fn plan(cli: &Path, data: &[OsString], install: &Install, is_file: &dyn Fn(&Path) -> bool) -> Option<SystemLauncher> {
    if install.flatpak {
        return None;
    }
    let args: Vec<OsString> = std::iter::once(OsString::from(crate::mcp::MINIMISED)).chain(data.iter().cloned()).collect();
    // Only when this CLI runs from that image's mount: the mount goes with the CLI, the image stays.
    if let (Some(image), Some(mount)) = (&install.appimage, &install.appdir)
        && cli.starts_with(mount)
    {
        return Some(SystemLauncher { program: PathBuf::from(image), args, helper: false });
    }
    let dir = cli.parent()?;
    let beside = APP_NAMES.iter().map(|n| dir.join(format!("{n}{}", std::env::consts::EXE_SUFFIX))).find(|p| is_file(p));
    if let Some(program) = beside {
        return Some(SystemLauncher { program, args, helper: false });
    }
    // The CLI on its own on a Mac: the MailCraft app macOS knows of, a copy of its own even when
    // one runs on another data folder (`-n`), not brought to the front (`-g`).
    cfg!(target_os = "macos").then(|| {
        let mut open: Vec<OsString> = ["-g", "-n", "-a", "MailCraft", "--args"].into_iter().map(OsString::from).collect();
        open.extend(args);
        SystemLauncher { program: PathBuf::from("/usr/bin/open"), args: open, helper: true }
    })
}

/// Keeps MailCraft running when the MCP client stops the CLI (and its process group).
fn detach(c: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        c.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = c;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Vec<OsString> {
        vec![OsString::from("--data"), OsString::from("/home/a/Mail")]
    }

    /// MailCraft is started on the CLI's data folder wherever the CLI was told it: by `--data`,
    /// or by `MAILCRAFT_DATA` (which a Mac's `open` doesn't pass on); left to find it where both
    /// look by themselves.
    #[test]
    fn mailcraft_is_started_on_the_data_folder_the_cli_was_told() {
        let root = std::env::temp_dir().join("Work");
        let told = vec![OsString::from("--data"), root.clone().into_os_string()];
        assert_eq!(data_option(&root, true, false), told);
        assert_eq!(data_option(&root, false, true), told, "MAILCRAFT_DATA");
        assert_eq!(data_option(&root, false, false), Vec::<OsString>::new());
        let relative = data_option(Path::new("Mail"), true, false);
        assert!(relative.get(1).is_some_and(|d| Path::new(d).is_absolute()), "{relative:?}");
    }

    /// MailCraft is started minimised, on the CLI's data folder: the app beside the CLI, an
    /// AppImage's image, on a Mac the app macOS knows of; never from inside a Flatpak.
    #[test]
    fn mailcraft_is_started_minimised_as_the_install_has_it() {
        let exe = |n: &str| format!("{n}{}", std::env::consts::EXE_SUFFIX);
        let want =
            |p: PathBuf| SystemLauncher { program: p, args: [OsString::from("--minimised")].into_iter().chain(data()).collect(), helper: false };
        let beside = plan(Path::new("/opt/mc/mailcraft-cli"), &data(), &Install::default(), &|p| p.ends_with(exe("mailcraft")));
        assert_eq!(beside, Some(want(Path::new("/opt/mc").join(exe("mailcraft")))));
        let bundle =
            plan(Path::new("/A/MailCraft.app/Contents/MacOS/mailcraft-cli"), &data(), &Install::default(), &|p| p.ends_with(exe("MailCraft")));
        assert_eq!(bundle, Some(want(Path::new("/A/MailCraft.app/Contents/MacOS").join(exe("MailCraft")))));
        let image = Install { appimage: Some("/home/a/M.AppImage".into()), appdir: Some("/tmp/.mount".into()), ..Install::default() };
        assert_eq!(plan(Path::new("/tmp/.mount/usr/bin/mailcraft-cli"), &data(), &image, &|_| true), Some(want(PathBuf::from("/home/a/M.AppImage"))));
        let flatpak = Install { flatpak: true, ..Install::default() };
        assert_eq!(plan(Path::new("/app/bin/mailcraft-cli"), &data(), &flatpak, &|_| true), None);
        let alone = plan(Path::new("/Users/a/bin/mailcraft-cli"), &[], &Install::default(), &|_| false);
        if cfg!(target_os = "macos") {
            let alone = alone.unwrap();
            assert_eq!((alone.program.as_path(), alone.helper), (Path::new("/usr/bin/open"), true));
            assert_eq!(alone.args, ["-g", "-n", "-a", "MailCraft", "--args", "--minimised"].map(OsString::from));
        } else {
            assert_eq!(alone, None, "no MailCraft beside the CLI");
        }
    }
}
