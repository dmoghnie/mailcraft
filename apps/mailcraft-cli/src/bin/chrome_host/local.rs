//! The socket MailCraft listens on for its Chrome extension, in its data folder (as MailCraft
//! finds it by default: `MAILCRAFT_DATA`, else the user's own app folder). Only a folder of this
//! user's alone is trusted, and only a socket this user's process listens on.
use super::frame::invalid;
use serde_json::Value;
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::PathBuf,
    time::Duration,
};

/// The longest line MailCraft sends: an action with its policy, a file to upload in base64.
const LINE_MOST: usize = mailcraft_engine::model::job::CHROME_UPLOAD_MOST / 3 * 4 + 64 * 1024;
/// The longest line sent to MailCraft: a reply with a file downloaded, in base64.
pub(super) const SENT_MOST: usize = mailcraft_engine::model::job::CHROME_DOWNLOAD_MOST / 3 * 4 + 64 * 1024;

/// Where MailCraft listens, for the data folder it uses by default.
pub(super) fn socket_path() -> Option<PathBuf> {
    mailcraft_engine::store::default_root().map(|data| mailcraft_net::worker::chrome_socket(&data))
}

/// MailCraft's socket at `path`, when it listens there: its folder this user's alone, and the
/// process on the other end this user's.
pub(super) fn connect(path: &std::path::Path) -> io::Result<UnixStream> {
    let me = nix::unistd::geteuid();
    let folder = fs::symlink_metadata(path.parent().ok_or_else(invalid)?)?;
    if !folder.is_dir() || folder.uid() != me.as_raw() || folder.mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "not this user's folder"));
    }
    let stream = UnixStream::connect(path)?;
    if nix::unistd::getpeereid(&stream).map_err(|_| invalid())?.0 != me {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "not this user's MailCraft"));
    }
    // Long enough for a downloaded file to go to MailCraft, which reads as it comes.
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    Ok(stream)
}

/// The next line MailCraft sent, at most [`LINE_MOST`] long; none once it closed.
pub(super) fn read_line(reader: &mut BufReader<UnixStream>) -> io::Result<Option<Value>> {
    let mut bytes = Vec::new();
    reader.by_ref().take(LINE_MOST as u64 + 1).read_until(b'\n', &mut bytes)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() > LINE_MOST || bytes.last() != Some(&b'\n') {
        return Err(invalid());
    }
    serde_json::from_slice(&bytes).map(Some).map_err(|_| invalid())
}

pub(super) fn write_line(mut stream: &UnixStream, value: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| invalid())?;
    if bytes.len() > SENT_MOST {
        return Err(invalid());
    }
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    stream.flush()
}
