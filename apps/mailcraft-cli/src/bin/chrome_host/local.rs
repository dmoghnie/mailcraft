//! Only the locator is a filesystem name. The separate pairing secret is never written to disk.
use super::frame::invalid;
use serde_json::Value;
use std::{
    fs::{self, DirBuilder, File},
    io::{self, Read, Write},
    os::unix::{
        fs::DirBuilderExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    time::{Duration, Instant},
};

pub(super) fn secret() -> io::Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(super) struct Endpoint {
    path: PathBuf,
    pub(super) listener: UnixListener,
}

impl Endpoint {
    pub(super) fn new(locator: &str) -> io::Result<Self> {
        let path = PathBuf::from("/tmp").join(format!("mailcraft-chrome-{locator}"));
        // An existing file, directory or symlink must never become our rendezvous.
        DirBuilder::new().mode(0o700).create(&path)?;
        let bound = UnixListener::bind(path.join("tab.sock"));
        let socket = match bound {
            Ok(listener) => Self { path, listener },
            Err(error) => {
                let _ = fs::remove_dir(path);
                return Err(error);
            }
        };
        socket.listener.set_nonblocking(true)?;
        Ok(socket)
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path.join("tab.sock"));
        let _ = fs::remove_dir(&self.path);
    }
}

const REQUEST_MAX: usize = 192 * 1024;
const IO_WINDOW: Duration = Duration::from_secs(3);

pub(super) struct Peer {
    pub(super) stream: UnixStream,
    pub(super) challenged: bool,
    bytes: Vec<u8>,
    deadline: Instant,
}

impl Peer {
    pub(super) fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self { stream, challenged: false, bytes: Vec::new(), deadline: Instant::now() + IO_WINDOW })
    }

    pub(super) fn challenge_complete(&mut self) {
        self.challenged = true;
        self.bytes.clear();
        self.deadline = Instant::now() + IO_WINDOW;
    }

    pub(super) fn request(&mut self) -> io::Result<Option<Value>> {
        if Instant::now() >= self.deadline {
            return Err(invalid());
        }
        let mut chunk = [0; 8192];
        let n = match self.stream.read(&mut chunk) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            other => other?,
        };
        if n == 0 || n.saturating_add(self.bytes.len()) > REQUEST_MAX {
            return Err(invalid());
        }
        self.bytes.extend_from_slice(&chunk[..n]);
        match self.bytes.iter().position(|&b| b == b'\n') {
            Some(at) if at + 1 == self.bytes.len() => serde_json::from_slice(&self.bytes[..at]).map(Some).map_err(|_| invalid()),
            Some(_) => Err(invalid()),
            None => Ok(None),
        }
    }
}

pub(super) fn respond(stream: &mut UnixStream, value: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| invalid())?;
    if bytes.len() > super::frame::MAX {
        return Err(invalid());
    }
    bytes.push(b'\n');
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut left = bytes.as_slice();
    while !left.is_empty() {
        match stream.write(left) {
            Ok(0) => return Err(invalid()),
            Ok(n) => left = &left[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            Err(e) => return Err(e),
        }
        if !left.is_empty() && Instant::now() >= deadline {
            return Err(invalid());
        }
    }
    Ok(())
}
