//! Bootstrap through the inherited stdin pipe. PostgreSQL owns the helper's stdout/stderr.
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Helper {
    child: Child,
    pub stream: TcpStream,
}

impl Helper {
    pub fn launch(exe: &Path, root: &Path, desktop: bool, stopping: Option<&std::sync::atomic::AtomicBool>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|_| io::Error::other("private channel unavailable"))?;
        let mut command = Command::new(exe);
        // Windows extensions bind to this helper's PE name. Other pglite apps can
        // use incompatible DLLs in pglite's default process-wide temporary cache.
        if std::env::var_os("PGLITE_RUNTIME_DIR").is_none() {
            command.env("PGLITE_RUNTIME_DIR", root.join(concat!("runtime-", env!("CARGO_PKG_VERSION"))));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .arg(if desktop { "--serve-desktop" } else { "--serve" })
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut handshake = || -> io::Result<TcpStream> {
            let mut input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
            input.write_all(&listener.local_addr()?.port().to_be_bytes())?;
            input.write_all(&secret)?;
            input.flush()?;
            // Leave the bootstrap pipe open as a lifetime signal for the database worker.
            child.stdin = Some(input);
            let until = Instant::now() + TIMEOUT;
            while Instant::now() < until && child.try_wait()?.is_none() {
                if stopping.is_some_and(|s| s.load(std::sync::atomic::Ordering::Acquire)) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                match listener.accept() {
                    Ok((mut candidate, _)) => {
                        candidate.set_nonblocking(false)?;
                        candidate.set_read_timeout(Some(Duration::from_millis(100)))?;
                        let mut proof = [0; 32];
                        if candidate.read_exact(&mut proof).is_ok() && proof == secret {
                            candidate.set_read_timeout(Some(Duration::from_secs(120)))?;
                            candidate.set_write_timeout(Some(TIMEOUT))?;
                            return Ok(candidate);
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                    Err(err) => return Err(err),
                }
            }
            Err(io::ErrorKind::TimedOut.into())
        };

        match handshake() {
            Ok(stream) => Ok(Self { child, stream }),
            Err(err) => {
                stop(&mut child);
                Err(err)
            }
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
        let until = Instant::now() + Duration::from_secs(3);
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        stop(&mut self.child);
    }
}

fn stop(child: &mut Child) {
    if let Ok(None) = child.try_wait() {
        let _ = child.kill();
    }
    let _ = child.wait();
}

pub fn connected(mut bootstrap: impl Read) -> io::Result<TcpStream> {
    let mut port = [0; 2];
    let mut secret = [0; 32];
    bootstrap.read_exact(&mut port)?;
    bootstrap.read_exact(&mut secret)?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, u16::from_be_bytes(port));
    let mut stream = TcpStream::connect_timeout(&address.into(), TIMEOUT)?;
    stream.write_all(&secret)?;
    Ok(stream)
}

/// One outstanding request at a time on this worker's private authenticated connection.
pub struct Client {
    _helper: Helper,
    reader: io::BufReader<TcpStream>,
    sequence: u64,
}

impl Client {
    pub fn open(exe: &Path, root: &Path, stopping: Option<&std::sync::atomic::AtomicBool>) -> io::Result<Self> {
        let helper = Helper::launch(exe, root, true, stopping)?;
        let reader = io::BufReader::new(helper.stream.try_clone()?);
        Ok(Self { _helper: helper, reader, sequence: 0 })
    }

    pub fn shutdown_handle(&self) -> io::Result<TcpStream> {
        self.reader.get_ref().try_clone()
    }

    pub fn call(&mut self, tool: &str, args: &serde_json::Value) -> io::Result<serde_json::Value> {
        use io::BufRead;
        let id = self.sequence.checked_add(1).ok_or(io::ErrorKind::InvalidInput)?;
        self.sequence = id;
        let rpc = serde_json::json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":tool,"arguments":args}});
        let bytes = serde_json::to_vec(&rpc)?;
        if bytes.len() >= 512 * 1024 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let socket = self.reader.get_mut();
        socket.write_all(&bytes)?;
        socket.write_all(b"\n")?;
        let mut bytes = Vec::new();
        (&mut self.reader).take(4_194_305).read_until(b'\n', &mut bytes)?;
        if bytes.len() > 4_194_304 || !bytes.ends_with(b"\n") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let response: serde_json::Value = serde_json::from_slice(&bytes)?;
        if response["id"].as_u64() != Some(id) || response.get("error").is_some() {
            return Err(io::Error::other("The local storage request failed."));
        }
        if response["result"]["isError"] == true {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let text = response["result"]["content"][0]["text"].as_str().ok_or(io::ErrorKind::InvalidData)?;
        Ok(serde_json::from_str(text)?)
    }
}
