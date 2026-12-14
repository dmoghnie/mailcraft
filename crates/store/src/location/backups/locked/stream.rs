//! A file of a locked backup, sealed in chunks as it's written and opened as it's read, so a
//! data file of many gigabytes never has to be held whole: the STREAM construction (Hoang,
//! Reyhanitabar, Rogaway and Vizár, "Online Authenticated-Encryption and its Nonce-Reuse
//! Misuse-Resistance") over AES-256-GCM, as RustCrypto's `aead-stream` and `age` build it.
//!
//! A sealed file is a nonce prefix of [`PREFIX`] bytes, new for each file, then its chunks: each
//! [`CHUNK`] bytes of the file (the last one fewer, and an empty file has one empty chunk)
//! sealed with its tag after it. A chunk's nonce is the prefix, its number (four bytes) and
//! whether it's the last (one byte), so a chunk moved is refused, and so is a file cut short at
//! a chunk's end or with more after its last. Every chunk is bound to the backup's `backup.json`
//! and to which file it is (`Lock::bound`).

use std::io::{self, Read, Write};

use aes_gcm::aead::consts::U12;
use aes_gcm::aead::{AeadInOut, Tag};
use aes_gcm::{Aes256Gcm, Nonce};
use zeroize::Zeroizing;

use super::{Lock, Sealed};

/// How much of a file each chunk holds.
pub(in super::super) const CHUNK: usize = 1 << 20;
/// A chunk's tag, and the nonce prefix a sealed file begins with.
const TAG: usize = 16;
const PREFIX: usize = 7;

/// How long a file of `plain` bytes is sealed in chunks of `chunk`: none past what a file holds.
pub(in super::super) fn sealed_len(plain: u64, chunk: usize) -> Option<u64> {
    let chunk = u64::try_from(chunk).ok().filter(|c| *c > 0)?;
    let chunks = plain.div_ceil(chunk).max(1);
    plain.checked_add(chunks.checked_mul(TAG as u64)?)?.checked_add(PREFIX as u64)
}

/// The nonce of chunk `number` of a file sealed with `prefix`.
fn nonce(prefix: &[u8; PREFIX], number: u32, last: bool) -> Nonce<U12> {
    let mut n = [0u8; 12];
    let (head, tail) = n.split_at_mut(PREFIX);
    head.copy_from_slice(prefix);
    let (count, end) = tail.split_at_mut(4);
    count.copy_from_slice(&number.to_be_bytes());
    if let Some(b) = end.first_mut() {
        *b = u8::from(last);
    }
    Nonce::<U12>::from(n)
}

fn damaged(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("a locked file is damaged or was changed ({what})"))
}

/// A file being sealed into `out` as it's written: [`Sealer::finish`] seals its last chunk.
pub(in super::super) struct Sealer<'a, W: Write> {
    cipher: &'a Aes256Gcm,
    bound: Vec<u8>,
    prefix: [u8; PREFIX],
    number: u32,
    chunk: usize,
    /// What's written and not yet sealed: at most a chunk.
    held: Zeroizing<Vec<u8>>,
    out: W,
}

impl<'a, W: Write> Sealer<'a, W> {
    /// A file of `lock`'s, `what` it is, sealed into `out` (its nonce prefix written at once).
    pub(in super::super) fn new(lock: &'a Lock, what: Sealed, out: W) -> io::Result<Sealer<'a, W>> {
        Sealer::with_chunk(lock, what, CHUNK, out)
    }

    pub(super) fn with_chunk(lock: &'a Lock, what: Sealed, chunk: usize, mut out: W) -> io::Result<Sealer<'a, W>> {
        let mut prefix = [0u8; PREFIX];
        getrandom::fill(&mut prefix).map_err(|e| io::Error::other(e.to_string()))?;
        out.write_all(&prefix)?;
        let chunk = chunk.max(1);
        Ok(Sealer {
            cipher: &lock.cipher,
            bound: lock.bound(what),
            prefix,
            number: 0,
            chunk,
            held: Zeroizing::new(Vec::with_capacity(chunk + TAG)),
            out,
        })
    }

    /// The chunk held, sealed and written.
    fn seal(&mut self, last: bool) -> io::Result<()> {
        let nonce = nonce(&self.prefix, self.number, last);
        let tag = self
            .cipher
            .encrypt_inout_detached(&nonce, &self.bound, self.held.as_mut_slice().into())
            .map_err(|_| io::Error::other("a chunk couldn't be sealed"))?;
        self.out.write_all(&self.held)?;
        self.out.write_all(&tag)?;
        self.held.clear();
        self.number = self.number.checked_add(1).ok_or_else(|| io::Error::other("the file is too big to seal"))?;
        Ok(())
    }

    /// The last chunk sealed: what it was written into.
    pub(in super::super) fn finish(mut self) -> io::Result<W> {
        self.seal(true)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Sealer<'_, W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        // A full chunk is sealed only once more comes: the last one is sealed as the last.
        if self.held.len() >= self.chunk {
            self.seal(false)?;
        }
        let n = data.len().min(self.chunk.saturating_sub(self.held.len()));
        self.held.extend_from_slice(data.get(..n).unwrap_or_default());
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A sealed file opened as it's read: each chunk's tag checked before any of it is given, and
/// the end only once the last chunk is. A chunk that isn't as it was sealed, or a file cut
/// short, is an error of kind [`io::ErrorKind::InvalidData`].
pub(in super::super) struct Opener<'a, R: Read> {
    cipher: &'a Aes256Gcm,
    bound: Vec<u8>,
    prefix: Option<[u8; PREFIX]>,
    number: u32,
    chunk: usize,
    input: R,
    /// The chunk opened, and how much of it is given.
    open: Zeroizing<Vec<u8>>,
    given: usize,
    /// A byte read past a full chunk, to tell it wasn't the last: the next one's first.
    ahead: Option<u8>,
    ended: bool,
}

impl<'a, R: Read> Opener<'a, R> {
    pub(in super::super) fn new(lock: &'a Lock, what: Sealed, input: R) -> Opener<'a, R> {
        Opener::with_chunk(lock, what, CHUNK, input)
    }

    pub(super) fn with_chunk(lock: &'a Lock, what: Sealed, chunk: usize, input: R) -> Opener<'a, R> {
        let chunk = chunk.max(1);
        Opener {
            cipher: &lock.cipher,
            bound: lock.bound(what),
            prefix: None,
            number: 0,
            chunk,
            input,
            open: Zeroizing::new(Vec::with_capacity(chunk + TAG)),
            given: 0,
            ahead: None,
            ended: false,
        }
    }

    /// Up to `want` more bytes read into `buf`; fewer only at the file's end.
    fn fill(&mut self, buf: &mut Vec<u8>, want: usize) -> io::Result<()> {
        let mut part = [0u8; 8192];
        while buf.len() < want {
            let room = (want - buf.len()).min(part.len());
            let n = match self.input.read(part.get_mut(..room).unwrap_or_default()) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            buf.extend_from_slice(part.get(..n).unwrap_or_default());
        }
        Ok(())
    }

    /// The next chunk read and opened.
    fn next_chunk(&mut self) -> io::Result<()> {
        let prefix = match self.prefix {
            Some(p) => p,
            None => {
                let mut head = Vec::with_capacity(PREFIX);
                self.fill(&mut head, PREFIX)?;
                let p: [u8; PREFIX] = head.try_into().map_err(|_| damaged("it's too short"))?;
                self.prefix = Some(p);
                p
            }
        };
        let want = self.chunk + TAG;
        let mut sealed = std::mem::take(&mut self.open);
        sealed.clear();
        if let Some(b) = self.ahead.take() {
            sealed.push(b);
        }
        self.fill(&mut sealed, want)?;
        // A full chunk is the last only when nothing comes after it.
        let last = sealed.len() < want || {
            let mut one = Vec::with_capacity(1);
            self.fill(&mut one, 1)?;
            self.ahead = one.first().copied();
            self.ahead.is_none()
        };
        let body = sealed.len().checked_sub(TAG).ok_or_else(|| damaged("a chunk is cut short"))?;
        let tag = Tag::<Aes256Gcm>::try_from(sealed.get(body..).unwrap_or_default()).map_err(|_| damaged("a chunk is cut short"))?;
        sealed.truncate(body);
        let nonce = nonce(&prefix, self.number, last);
        self.cipher
            .decrypt_inout_detached(&nonce, &self.bound, sealed.as_mut_slice().into(), &tag)
            .map_err(|_| damaged("a chunk isn't as it was sealed"))?;
        self.number = self.number.checked_add(1).ok_or_else(|| damaged("too many chunks"))?;
        self.ended = last;
        self.open = sealed;
        self.given = 0;
        Ok(())
    }
}

impl<R: Read> Read for Opener<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let left = self.open.get(self.given..).unwrap_or_default();
            if !left.is_empty() {
                let n = left.len().min(buf.len());
                buf.get_mut(..n).unwrap_or_default().copy_from_slice(left.get(..n).unwrap_or_default());
                self.given += n;
                return Ok(n);
            }
            if self.ended || buf.is_empty() {
                return Ok(0);
            }
            self.next_chunk()?;
        }
    }
}

/// `plain` sealed whole, in chunks of `chunk` (the fuzz target's and the tests').
pub(super) fn seal_all(lock: &Lock, what: Sealed, chunk: usize, plain: &[u8]) -> io::Result<Vec<u8>> {
    let mut sealer = Sealer::with_chunk(lock, what, chunk, Vec::new())?;
    sealer.write_all(plain)?;
    sealer.finish()
}

/// `sealed` opened whole into `out`, in chunks of `chunk` (the fuzz target's and the tests').
pub(super) fn open_all(lock: &Lock, what: Sealed, chunk: usize, sealed: &[u8], out: &mut Vec<u8>) -> io::Result<()> {
    Opener::with_chunk(lock, what, chunk, sealed).read_to_end(out).map(|_| ())
}
