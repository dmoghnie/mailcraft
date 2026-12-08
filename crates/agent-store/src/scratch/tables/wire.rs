//! A small PostgreSQL wire-protocol client for one agent statement. It logs in as the session's
//! own role over the store's private socket, so the statement runs with that role's privileges
//! alone: there is no more privileged identity on the connection to go back to.
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The protocol version 3.0, and the code a cancel request carries.
const PROTOCOL: i32 = 196_608;
const CANCEL: i32 = 80_877_102;
/// The largest message taken outside an agent's answer.
const CONTROL_MESSAGE: usize = 64 * 1024;

/// A server error: its SQLSTATE and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ServerError {
    pub(super) code: String,
    pub(super) message: String,
}

/// Why reading an answer stopped.
#[derive(Debug)]
pub(super) enum Failure {
    /// The deadline passed with no answer.
    Time,
    /// More rows than allowed came back.
    Rows,
    /// More bytes than allowed came back, or one message was larger than that.
    Bytes,
    /// The server refused the statement.
    Server(ServerError),
    /// The statement read or wrote with COPY, which these tools don't carry.
    Copy,
    /// The connection broke or the server said something this client doesn't take.
    Broken,
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) { Failure::Time } else { Failure::Broken }
    }
}

/// What one statement gave back.
#[derive(Debug, Default)]
pub(super) struct Answer {
    pub(super) columns: Vec<String>,
    pub(super) rows: Vec<Vec<Option<String>>>,
    /// The server's command tag (`SELECT 3`, `CREATE TABLE`, `NOTIFY`…): what really ran.
    pub(super) tag: String,
    /// The transaction's state after it: `T` in a transaction, `E` failed, `I` none.
    pub(super) status: u8,
}

/// How much of an answer is taken.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bounds {
    pub(super) rows: usize,
    pub(super) bytes: usize,
}

pub(super) struct Connection {
    stream: UnixStream,
    socket: PathBuf,
    pid: i32,
    key: i32,
    /// The largest message taken: anything bigger ends the connection's use.
    largest: usize,
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

fn message(kind: u8, body: &[u8]) -> io::Result<Vec<u8>> {
    let length = i32::try_from(body.len().saturating_add(4)).map_err(|_| broken("message too long"))?;
    let mut out = Vec::with_capacity(body.len().saturating_add(5));
    out.push(kind);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(body);
    Ok(out)
}

fn cstring(out: &mut Vec<u8>, text: &str) -> io::Result<()> {
    if text.as_bytes().contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "text with a NUL byte"));
    }
    out.extend_from_slice(text.as_bytes());
    out.push(0);
    Ok(())
}

/// The fields of an ErrorResponse.
pub(super) fn server_error(body: &[u8]) -> ServerError {
    let mut error = ServerError { code: String::new(), message: String::new() };
    for field in body.split(|b| *b == 0) {
        match field.split_first() {
            Some((b'C', value)) => error.code = String::from_utf8_lossy(value).into_owned(),
            Some((b'M', value)) => error.message = String::from_utf8_lossy(value).into_owned(),
            _ => {}
        }
    }
    error
}

/// `N` big-endian bytes at `at`.
fn bytes_at<const N: usize>(body: &[u8], at: usize) -> io::Result<[u8; N]> {
    body.get(at..at.saturating_add(N)).and_then(|b| b.try_into().ok()).ok_or_else(|| broken("short message"))
}

fn i16_at(body: &[u8], at: usize) -> io::Result<i16> {
    Ok(i16::from_be_bytes(bytes_at::<2>(body, at)?))
}

fn i32_at(body: &[u8], at: usize) -> io::Result<i32> {
    Ok(i32::from_be_bytes(bytes_at::<4>(body, at)?))
}

/// A RowDescription's column names.
pub(super) fn columns(body: &[u8]) -> io::Result<Vec<String>> {
    let count = usize::try_from(i16_at(body, 0)?).map_err(|_| broken("column count"))?;
    let mut at = 2;
    let mut names = Vec::with_capacity(count.min(1664));
    for _ in 0..count {
        let rest = body.get(at..).ok_or_else(|| broken("short row description"))?;
        let end = rest.iter().position(|b| *b == 0).ok_or_else(|| broken("column name"))?;
        names.push(String::from_utf8_lossy(rest.get(..end).unwrap_or_default()).into_owned());
        // The name's NUL, then table OID, column number, type OID, size, modifier and format.
        at = at.saturating_add(end).saturating_add(1).saturating_add(18);
    }
    Ok(names)
}

/// A DataRow's values, as text.
pub(super) fn values(body: &[u8]) -> io::Result<Vec<Option<String>>> {
    let count = usize::try_from(i16_at(body, 0)?).map_err(|_| broken("value count"))?;
    let mut at = 2;
    let mut row = Vec::with_capacity(count.min(1664));
    for _ in 0..count {
        let length = i32_at(body, at)?;
        at = at.saturating_add(4);
        if length < 0 {
            row.push(None);
            continue;
        }
        let end = at.saturating_add(usize::try_from(length).map_err(|_| broken("value length"))?);
        let value = body.get(at..end).ok_or_else(|| broken("short value"))?;
        row.push(Some(String::from_utf8_lossy(value).into_owned()));
        at = end;
    }
    Ok(row)
}

impl Connection {
    /// Log in as `user` to `database` over the socket at `socket`, within `wait`.
    pub(super) fn open(socket: &Path, user: &str, database: &str, wait: Duration) -> Result<Self, Failure> {
        let stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(wait))?;
        stream.set_write_timeout(Some(wait))?;
        let mut body = PROTOCOL.to_be_bytes().to_vec();
        for (name, value) in [("user", user), ("database", database), ("client_encoding", "UTF8"), ("application_name", "mailcraft-agent")] {
            cstring(&mut body, name)?;
            cstring(&mut body, value)?;
        }
        body.push(0);
        let length = i32::try_from(body.len().saturating_add(4)).map_err(|_| broken("startup"))?;
        let mut packet = length.to_be_bytes().to_vec();
        packet.extend_from_slice(&body);
        let mut connection = Self { stream, socket: socket.to_path_buf(), pid: 0, key: 0, largest: CONTROL_MESSAGE };
        connection.stream.write_all(&packet)?;
        loop {
            let (kind, body) = connection.receive()?;
            match kind {
                // Authentication: only "no password needed" is taken; the socket is private.
                b'R' if i32_at(&body, 0)? == 0 => {}
                b'R' => return Err(Failure::Broken),
                b'K' => {
                    connection.pid = i32_at(&body, 0)?;
                    connection.key = i32_at(&body, 4)?;
                }
                b'E' => return Err(Failure::Server(server_error(&body))),
                b'Z' => return Ok(connection),
                _ => {}
            }
        }
    }

    /// The server process serving this connection.
    pub(super) fn pid(&self) -> i32 {
        self.pid
    }

    /// Wait at most until `deadline` for each answer.
    pub(super) fn until(&mut self, deadline: Instant) -> io::Result<()> {
        let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        self.stream.set_read_timeout(Some(left))?;
        self.stream.set_write_timeout(Some(left))
    }

    fn receive(&mut self) -> Result<(u8, Vec<u8>), Failure> {
        let mut header = [0u8; 5];
        self.stream.read_exact(&mut header)?;
        let length = i32::from_be_bytes([header[1], header[2], header[3], header[4]]);
        let length = usize::try_from(length).ok().and_then(|n| n.checked_sub(4)).ok_or_else(|| broken("message length"))?;
        if length > self.largest {
            return Err(Failure::Bytes);
        }
        let mut body = vec![0u8; length];
        self.stream.read_exact(&mut body)?;
        Ok((header[0], body))
    }

    /// Run MailCraft's own statements (never an agent's text) with the simple protocol, and
    /// return the last one's answer.
    pub(super) fn simple(&mut self, sql: &str) -> Result<Answer, Failure> {
        let mut body = Vec::new();
        cstring(&mut body, sql)?;
        self.stream.write_all(&message(b'Q', &body)?)?;
        self.collect(Bounds { rows: 16, bytes: 4096 }, false)
    }

    /// Run one statement of an agent's with the extended protocol, which takes exactly one
    /// statement: a second one after a `;` is refused by the server before anything runs.
    pub(super) fn statement(&mut self, sql: &str, bounds: Bounds) -> Result<Answer, Failure> {
        self.largest = bounds.bytes.saturating_add(CONTROL_MESSAGE);
        let mut parse = Vec::new();
        cstring(&mut parse, "")?;
        cstring(&mut parse, sql)?;
        parse.extend_from_slice(&0i16.to_be_bytes());
        // Unnamed portal and statement, no parameters, every result column as text.
        let bind = [0u8, 0, 0, 0, 0, 0, 0, 0];
        let mut execute = vec![0u8];
        let limit = i32::try_from(bounds.rows.saturating_add(1)).unwrap_or(i32::MAX);
        execute.extend_from_slice(&limit.to_be_bytes());
        let mut wire = message(b'P', &parse)?;
        wire.extend(message(b'B', &bind)?);
        wire.extend(message(b'D', b"P\0")?);
        wire.extend(message(b'E', &execute)?);
        wire.extend(message(b'S', &[])?);
        self.stream.write_all(&wire)?;
        let answer = self.collect(bounds, true);
        self.largest = CONTROL_MESSAGE;
        answer
    }

    /// Read until the server is ready again. A limit passed ends the connection's use: the
    /// caller drops it.
    fn collect(&mut self, bounds: Bounds, agent: bool) -> Result<Answer, Failure> {
        let mut answer = Answer::default();
        let mut bytes = 0usize;
        let mut failure = None;
        loop {
            let (kind, body) = self.receive()?;
            match kind {
                b'T' => answer.columns = columns(&body)?,
                b'D' => {
                    bytes = bytes.saturating_add(body.len());
                    if answer.rows.len() >= bounds.rows {
                        return Err(Failure::Rows);
                    }
                    if bytes > bounds.bytes {
                        return Err(Failure::Bytes);
                    }
                    answer.rows.push(values(&body)?);
                }
                b'C' => answer.tag = String::from_utf8_lossy(body.split(|b| *b == 0).next().unwrap_or_default()).into_owned(),
                b's' => return Err(Failure::Rows),
                b'E' => failure = failure.or(Some(Failure::Server(server_error(&body)))),
                // COPY FROM STDIN: refused, then the server waits for a Sync of its own.
                b'G' if agent => {
                    let mut fail = Vec::new();
                    cstring(&mut fail, "COPY isn't available to agents")?;
                    let mut wire = message(b'f', &fail)?;
                    wire.extend(message(b'S', &[])?);
                    self.stream.write_all(&wire)?;
                    failure = Some(Failure::Copy);
                }
                // COPY TO STDOUT: its data is counted, and taken no further.
                b'H' if agent => failure = Some(Failure::Copy),
                b'd' if agent => {
                    bytes = bytes.saturating_add(body.len());
                    if bytes > bounds.bytes {
                        return Err(Failure::Bytes);
                    }
                }
                b'G' | b'H' | b'W' | b'd' => return Err(Failure::Broken),
                b'Z' => {
                    answer.status = body.first().copied().unwrap_or(b'E');
                    return match failure {
                        Some(failure) => Err(failure),
                        None => Ok(answer),
                    };
                }
                // Parse, bind and copy-done notes, notices, notifications and settings.
                _ => {}
            }
        }
    }

    /// Ask the server to stop what this connection is running, over a second connection.
    pub(super) fn cancel(&self) {
        let Ok(mut other) = UnixStream::connect(&self.socket) else { return };
        let _ = other.set_write_timeout(Some(Duration::from_secs(1)));
        let mut packet = 16i32.to_be_bytes().to_vec();
        packet.extend_from_slice(&CANCEL.to_be_bytes());
        packet.extend_from_slice(&self.pid.to_be_bytes());
        packet.extend_from_slice(&self.key.to_be_bytes());
        let _ = other.write_all(&packet);
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.stream.set_write_timeout(Some(Duration::from_millis(200)));
        if let Ok(terminate) = message(b'X', &[]) {
            let _ = self.stream.write_all(&terminate);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_descriptions_and_values_read_back() -> io::Result<()> {
        let mut description = 2i16.to_be_bytes().to_vec();
        for name in ["id", "note"] {
            description.extend_from_slice(name.as_bytes());
            description.extend_from_slice(&[0; 19]);
        }
        assert_eq!(columns(&description)?, ["id", "note"]);
        let mut row = 2i16.to_be_bytes().to_vec();
        row.extend_from_slice(&1i32.to_be_bytes());
        row.push(b'7');
        row.extend_from_slice(&(-1i32).to_be_bytes());
        assert_eq!(values(&row)?, [Some("7".to_owned()), None]);
        Ok(())
    }

    #[test]
    fn short_or_lying_messages_are_errors_not_panics() {
        assert!(columns(&[]).is_err());
        assert!(columns(&[0, 2, b'a']).is_err());
        assert!(values(&[0, 1, 0, 0, 0, 9, b'x']).is_err());
        assert!(values(&[0, 1, 0x7f, 0xff, 0xff, 0xff]).is_err());
        assert!(values(&[0xff, 0xff]).is_err());
        assert_eq!(
            server_error(b"SERROR\0C42501\0Mpermission denied\0\0"),
            ServerError { code: "42501".into(), message: "permission denied".into() }
        );
    }

    #[test]
    fn a_statement_with_a_nul_byte_is_refused_before_sending() {
        assert!(cstring(&mut Vec::new(), "SELECT 1\0; DROP TABLE x").is_err());
    }
}
