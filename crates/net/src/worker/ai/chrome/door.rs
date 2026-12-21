//! The socket MailCraft's Chrome host connects to: `chrome/chrome.sock` in the data folder, the
//! folder only this user's (0700), so no one else reaches it. One left by a MailCraft that
//! didn't close cleanly answers nothing and is replaced; one that answers is another MailCraft's
//! on this data folder, left alone. Each peer is checked before a byte is read (`peer.rs`).
use super::*;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Weak;
use std::sync::atomic::{AtomicBool, Ordering};

/// The folder in the data folder, and the socket in it, where the host finds MailCraft
/// ([`super::super::chrome_socket`]).
pub(super) const FOLDER: &str = "chrome";
pub(super) const SOCKET: &str = "chrome.sock";
/// The host's name, where MailCraft's installers put it.
const HOST: &str = "mailcraft-chrome-host";
/// How often the door looks for a new connection, and whether it's still wanted.
const POLL: Duration = Duration::from_millis(100);

/// Where MailCraft's own Chrome host is, for MailCraft at `exe`: beside it (a build folder), or
/// in the app's `Contents/Helpers` (the macOS package).
pub fn host_paths(exe: &Path) -> Vec<PathBuf> {
    let Some(dir) = exe.parent() else { return Vec::new() };
    let mut paths = vec![dir.join(HOST)];
    if let Some(contents) = dir.parent() {
        paths.push(contents.join("Helpers").join(HOST));
    }
    paths
}

/// `data`'s folder for the socket, made this user's alone: never a link, never another's.
pub(super) fn folder(data: &Path) -> io::Result<PathBuf> {
    let dir = data.join(FOLDER);
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        other => other?,
    }
    let meta = fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.uid() != nix::unistd::geteuid().as_raw() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the Chrome folder isn't this user's"));
    }
    if meta.mode() & 0o077 != 0 {
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

/// Listen at `path`: a socket left there that answers nothing is taken over; one that answers,
/// or anything else there, is left alone.
pub(super) fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "something else is where the Chrome socket goes"));
        }
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "another MailCraft listens for Chrome on this data folder"));
        }
        fs::remove_file(path)?;
    }
    UnixListener::bind(path)
}

/// The socket listened on, on a thread of its own; dropped, it stops and its file goes.
pub(super) struct Door {
    stop: Arc<AtomicBool>,
    path: PathBuf,
    inode: u64,
}

impl Door {
    pub(super) fn open(data: &Path, hosts: Vec<PathBuf>, state: Weak<Mutex<State>>, sink: Sink) -> io::Result<Door> {
        let path = folder(data)?.join(SOCKET);
        let listener = bind(&path)?;
        listener.set_nonblocking(true)?;
        let inode = fs::symlink_metadata(&path)?.ino();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let started = spawn("chrome-door", move || {
            while !stopped.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => take(stream, &hosts, &state, &sink),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(POLL),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        log::warn!("Chrome's socket stopped listening: {e}");
                        break;
                    }
                }
            }
        });
        if let Err(e) = started {
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        Ok(Door { stop, path, inode })
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Only the socket this door made: another MailCraft's that took over since stays.
        if fs::symlink_metadata(&self.path).is_ok_and(|m| m.ino() == self.inode) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A new connection: served when its peer is this user's MailCraft host and there's room.
fn take(stream: UnixStream, hosts: &[PathBuf], state: &Weak<Mutex<State>>, sink: &Sink) {
    let facts = peer::facts(&stream);
    if !peer::allowed(&facts, nix::unistd::geteuid().as_raw(), hosts) {
        log::warn!("a connection to Chrome's socket was refused: not this user's MailCraft Chrome host");
        return;
    }
    let Some(shared) = state.upgrade() else { return };
    {
        let mut s = lock(&shared);
        if s.open >= CONNECTIONS_MOST {
            return;
        }
        s.open += 1;
    }
    drop(shared);
    if stream.set_nonblocking(false).is_err() {
        if let Some(shared) = state.upgrade() {
            let mut s = lock(&shared);
            s.open = s.open.saturating_sub(1);
        }
        return;
    }
    let (state, sink) = (state.clone(), sink.clone());
    let opened = state.clone();
    if spawn("chrome-connection", move || conn::serve(stream, state, sink)).is_err()
        && let Some(shared) = opened.upgrade()
    {
        let mut s = lock(&shared);
        s.open = s.open.saturating_sub(1);
    }
}
