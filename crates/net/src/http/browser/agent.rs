//! MailCraft's private, explicitly selected agent-browser CLI session.
use super::proxy::Proxy;
use crate::{NetError, Result, stream::stop::Stop};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn problem(message: &str) -> NetError {
    NetError::Protocol(message.into())
}

pub(super) struct AgentBrowser {
    cli: PathBuf,
    session: String,
    work: PathBuf,
    _proxy: Proxy,
    pub(super) address: SocketAddr,
}
impl AgentBrowser {
    pub(super) fn start(blocked: mailcraft_model::job::BrowserNetworkPolicy, deadline: Instant, stop: &Stop) -> Result<Self> {
        let cli = find(&places()?).ok_or_else(|| problem("install agent-browser or choose the CEF provider in AI settings"))?;
        let mut random = [0; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random)
            .map_err(|_| problem("cannot create a private browser session"))?;
        let session = format!("mailcraft-{:032x}", u128::from_ne_bytes(random));
        let work = std::env::temp_dir().join(&session);
        let proxy = Proxy::start_with_policy(blocked)?;
        super::create_profile_dir(&work)?;
        let mut driver = Self { cli, session, work, _proxy: proxy, address: SocketAddr::from(([127, 0, 0, 1], 0)) };
        fs::write(driver.work.join("config.json"), b"{}")?;
        let mut cmd = driver.command();
        cmd.args(["--engine", "chrome", "--no-auto-connect", "--pin-tab", "--no-webmcp", "--profile"])
            .arg(driver.work.join("profile"))
            .arg("--proxy")
            .arg(format!("http://{}", driver._proxy.address()))
            .args(["--proxy-bypass", "<-loopback>", "--args", "--disable-quic,--force-webrtc-ip-handling-policy=disable_non_proxied_udp"]);
        #[cfg(target_os = "macos")]
        {
            let chrome = Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
            if chrome.is_file() {
                cmd.arg("--executable-path").arg(chrome);
            }
        }
        cmd.args(["open", "about:blank"]);
        launch(cmd, deadline, stop)?;
        let mut cmd = driver.command();
        cmd.args(["get", "cdp-url"]);
        let value = invoke(cmd, None, deadline, stop)?;
        let address = value["data"]["cdpUrl"]
            .as_str()
            .and_then(|url| url.strip_prefix("ws://"))
            .and_then(|tail| tail.split_once("/devtools/browser/"))
            .and_then(|(address, _)| address.parse::<SocketAddr>().ok())
            .filter(|address| address.ip().is_loopback() && address.port() != 0)
            .ok_or_else(|| problem("agent-browser did not provide a loopback debugging endpoint"))?;
        driver.address = address;
        Ok(driver)
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.cli);
        for (name, _) in std::env::vars_os() {
            let key = name.to_string_lossy().to_ascii_uppercase();
            if key.starts_with("AGENT_BROWSER_") || matches!(key.as_str(), "HTTP_PROXY" | "HTTPS_PROXY" | "ALL_PROXY" | "NO_PROXY") {
                cmd.env_remove(name);
            }
        }
        cmd.current_dir(&self.work).arg("--config").arg(self.work.join("config.json")).args(["--session", &self.session, "--json"]);
        cmd
    }

    /// Supply page content through standard input, keeping it out of the system's process list.
    pub(super) fn action(&self, words: &[&str], deadline: Instant, stop: &Stop) -> Result<Value> {
        let mut cmd = self.command();
        cmd.args(["batch", "--bail", "--omit-command"]);
        let result = invoke(cmd, Some(serde_json::to_vec(&json!([words])).map_err(|_| problem("invalid browser input"))?), deadline, stop)?;
        let first = result.as_array().and_then(|rows| rows.first()).ok_or_else(|| problem("agent-browser returned an invalid command result"))?;
        if first["success"] != true {
            return Err(problem("agent-browser could not complete the requested action"));
        }
        Ok(first["result"].clone())
    }
}
impl Drop for AgentBrowser {
    fn drop(&mut self) {
        let mut cmd = self.command();
        cmd.arg("close");
        let _ = invoke(cmd, None, Instant::now() + Duration::from_secs(3), &Stop::default());
        let _ = fs::remove_dir_all(&self.work);
    }
}

/// Where agent-browser is looked for, in order: beside MailCraft (bundled), then where an
/// install puts it. Never the whole `PATH`, so what runs is one of these.
pub(super) fn places() -> Result<Vec<PathBuf>> {
    let name = if cfg!(windows) { "agent-browser.exe" } else { "agent-browser" };
    let dir = std::env::current_exe()?.parent().ok_or_else(|| problem("cannot locate MailCraft"))?.to_owned();
    let candidates = [
        Some(dir.join("../Helpers").join(name)),
        Some(dir.join(name)),
        std::env::home_dir().map(|home| home.join(".local/bin").join(name)),
        Some(Path::new("/opt/homebrew/bin").join(name)),
        Some(Path::new("/usr/local/bin").join(name)),
    ];
    Ok(candidates.into_iter().flatten().collect())
}

/// The first of `places` that is a file.
pub(super) fn find(places: &[PathBuf]) -> Option<PathBuf> {
    places.iter().find(|p| p.is_file()).cloned()
}

fn launch(cmd: Command, deadline: Instant, stop: &Stop) -> Result<()> {
    match invoke(cmd, None, deadline, stop) {
        Ok(reply) if reply["success"] == true => Ok(()),
        Err(e) if stop.stopped() || Instant::now() >= deadline => Err(e),
        _ => {
            Err(NetError::Refused("agent-browser could not start Chromium. Check the agent-browser installation or choose CEF in AI settings".into()))
        }
    }
}

fn invoke(mut cmd: Command, input: Option<Vec<u8>>, deadline: Instant, stop: &Stop) -> Result<Value> {
    if stop.stopped() || Instant::now() >= deadline {
        return Err(problem("browser action stopped or timed out"));
    }
    let mut child = cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| problem("agent-browser output unavailable"))?;
    let stdin = child.stdin.take();
    let reader = std::thread::Builder::new().name("browser-command".into()).spawn(move || -> std::io::Result<Vec<u8>> {
        if let (Some(mut stream), Some(bytes)) = (stdin, input) {
            stream.write_all(&bytes)?;
        }
        let mut bytes = Vec::new();
        stdout.take((super::super::script::MAX_RESPONSE + 1) as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let Ok(reader) = reader else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(problem("cannot read agent-browser output"));
    };
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(problem("agent-browser could not complete the requested command"));
            }
            break;
        }
        if stop.stopped() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(problem("browser action stopped or timed out"));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let bytes = reader.join().map_err(|_| problem("agent-browser output interrupted"))??;
    if bytes.len() > super::super::script::MAX_RESPONSE {
        return Err(problem("agent-browser returned too much data"));
    }
    serde_json::from_slice(&bytes).map_err(|_| problem("agent-browser returned an invalid reply"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_agent_browser_names_the_route_and_recovery() {
        let file = std::env::current_exe().unwrap();
        let error = launch(Command::new(file.join("missing")), Instant::now() + Duration::from_secs(2), &Stop::default()).unwrap_err();
        assert!(error.to_string().contains("agent-browser") && error.to_string().contains("choose CEF"));
    }
}
