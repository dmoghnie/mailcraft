//! A dedicated copy of the packaged CEF browser for a script run.
use crate::{NetError, Result, stream::stop::Stop};
use std::fs;
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(super) struct OwnedCef {
    child: Option<Child>,
    profile: PathBuf,
    pub(super) address: SocketAddr,
}

fn error(message: &str) -> NetError {
    NetError::Protocol(message.into())
}

/// Where the packaged CEF browser is for MailCraft at `exe`: in the app bundle's Helpers on a
/// Mac, in `cef` beside the program elsewhere. It may not be there.
pub(super) fn helper(exe: &Path) -> Result<PathBuf> {
    let dir = exe.parent().ok_or_else(|| error("cannot locate the packaged CEF browser"))?;
    #[cfg(target_os = "macos")]
    let helper = dir.parent().ok_or_else(|| error("invalid MailCraft bundle path"))?.join("Helpers/cefclient.app/Contents/MacOS/cefclient");
    #[cfg(not(target_os = "macos"))]
    let helper = dir.join("cef").join(if cfg!(windows) { "cefclient.exe" } else { "cefclient" });
    Ok(helper)
}

impl OwnedCef {
    pub(super) fn start(deadline: Instant, stop: &Stop) -> Result<Self> {
        #[cfg(test)]
        if let Some(helper) = std::env::var_os("MAILCRAFT_TEST_CEF_HELPER") {
            return Self::launch(Path::new(&helper), deadline, stop);
        }
        Self::launch(&helper(&std::env::current_exe()?)?, deadline, stop)
    }

    fn launch(helper: &Path, deadline: Instant, stop: &Stop) -> Result<Self> {
        if !helper.is_file() {
            return Err(error("this installation has no bundled CEF browser. Select a configured browser debugging endpoint in AI settings"));
        }
        if stop.stopped() {
            return Err(error("browser run stopped"));
        }
        let mut id = [0; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut id).map_err(|_| error("cannot create a private browser profile"))?;
        let profile = std::env::temp_dir().join(format!("mailcraft-cef-{:032x}", u128::from_ne_bytes(id)));
        super::create_profile_dir(&profile)?;
        let mut browser = Self { child: None, profile, address: SocketAddr::from(([127, 0, 0, 1], 0)) };
        let mut cache = std::ffi::OsString::from("--cache-path=");
        cache.push(&browser.profile);
        let mut command = Command::new(helper);
        #[cfg(target_os = "macos")]
        {
            // Chromium otherwise resolves the outer MailCraft.app as its own bundle and traps
            // while locating its resources and subprocesses when nested under Contents/Helpers.
            let contents = helper.parent().and_then(Path::parent).ok_or_else(|| error("invalid packaged CEF path"))?;
            let bundle = contents.parent().ok_or_else(|| error("invalid packaged CEF bundle"))?;
            let mut main = std::ffi::OsString::from("--main-bundle-path=");
            main.push(bundle);
            let mut framework = std::ffi::OsString::from("--framework-dir-path=");
            framework.push(contents.join("Frameworks/Chromium Embedded Framework.framework"));
            command.arg(main).arg(framework).args(["--mailcraft-owned", "--use-views", "--initial-show-state=hidden", "--no-activate"]);
        }
        browser.child = Some(
            command
                .args([
                    "--remote-debugging-address=127.0.0.1",
                    "--remote-debugging-port=0",
                    "--url=about:blank",
                    "--disable-quic",
                    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
                ])
                .arg(cache)
                .stdin(if cfg!(target_os = "macos") { Stdio::piped() } else { Stdio::null() })
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let port_file = browser.profile.join("DevToolsActivePort");
        let limit = deadline.min(Instant::now() + Duration::from_secs(15));
        while Instant::now() < limit && !stop.stopped() {
            if let Some(child) = &mut browser.child
                && child.try_wait()?.is_some()
            {
                return Err(error("the bundled CEF browser exited during startup"));
            }
            if let Ok(file) = fs::File::open(&port_file) {
                let mut data = String::new();
                file.take(512).read_to_string(&mut data)?;
                if let Some(port) = data.lines().next().and_then(|line| line.parse::<u16>().ok()).filter(|port| *port != 0) {
                    browser.address.set_port(port);
                    return Ok(browser);
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Err(error(if stop.stopped() { "browser run stopped" } else { "the bundled CEF browser did not start before the deadline" }))
    }
}

impl Drop for OwnedCef {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // The macOS bootstrap watches this pipe even when MailCraft exits unexpectedly.
            // Closing it starts CEF's graceful shutdown; reap a stuck bootstrap as a fallback.
            if child.stdin.take().is_some() {
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    if child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.profile);
    }
}
