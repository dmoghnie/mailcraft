//! Lines of JSON on the Chrome host's socket, each at most a set size.
use serde_json::Value;
use std::io::{BufRead, BufReader, Read as _, Write};
use std::os::unix::net::UnixStream;

/// The longest line from the host: a reply with a file downloaded, in base64.
pub(super) const LINE_MOST: usize = mailcraft_model::job::CHROME_DOWNLOAD_MOST / 3 * 4 + 64 * 1024;
/// The longest line MailCraft sends: an action with its policy, a file to upload in base64.
const SENT_MOST: usize = mailcraft_model::job::CHROME_UPLOAD_MOST / 3 * 4 + 64 * 1024;

pub(super) enum Read {
    Line(Value),
    /// Nothing more yet.
    Idle,
    /// The other side closed, or sent too much or what isn't JSON.
    Closed,
}

pub(super) struct Lines {
    reader: BufReader<UnixStream>,
    buf: Vec<u8>,
    most: usize,
}

impl Lines {
    pub(super) fn new(stream: UnixStream, most: usize) -> Lines {
        Lines { reader: BufReader::new(stream), buf: Vec::new(), most }
    }

    /// The next line, once all of it came. A read that times out keeps what came of the line.
    pub(super) fn next(&mut self) -> Read {
        let left = (self.most + 1).saturating_sub(self.buf.len()) as u64;
        match self.reader.by_ref().take(left).read_until(b'\n', &mut self.buf) {
            Ok(0) => Read::Closed,
            Ok(_) if self.buf.len() > self.most => Read::Closed,
            Ok(_) if self.buf.last() == Some(&b'\n') => {
                let line = std::mem::take(&mut self.buf);
                serde_json::from_slice(&line).map_or(Read::Closed, Read::Line)
            }
            Ok(_) => Read::Idle,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                if self.buf.len() > self.most { Read::Closed } else { Read::Idle }
            }
            Err(_) => Read::Closed,
        }
    }
}

pub(super) fn write_line(mut stream: &UnixStream, value: &Value) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    if bytes.len() > SENT_MOST {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "message too long"));
    }
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    stream.flush()
}
