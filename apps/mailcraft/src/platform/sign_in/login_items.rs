//! What a Mac's Login Items say of a launch agent, read from `sfltool dumpbtm`: the records
//! Background Task Management keeps of what starts at sign-in, one per item, each with the URL of
//! its launch agent's file and its disposition, as
//!
//! ```text
//!  #3:
//!                  Name: mailcraft
//!                  Type: legacy agent (0x10008)
//!           Disposition: [enabled, disallowed, notified] (0x9)
//!                   URL: file:///Users/ann/Library/LaunchAgents/io.github.zidan44.MailCraft.plist
//! ```
//!
//! "allowed" or "disallowed" there is the item's switch under System Settings › General › Login
//! Items (Login Items & Extensions from macOS 15), in its list Allow in the Background (App
//! Background Activity in macOS 26). `launchctl print-disabled` doesn't follow that switch, nor
//! does whether launchd has the agent loaded (one just written is loaded at the next sign-in):
//! macOS 26 had an agent turned off there still "enabled" in the one and unloaded in both cases.
//!
//! The tool's output is read as hostile: whatever it holds, this gives an answer or none, never a
//! panic. Std alone, so the fuzz target can take this file as it is
//! (`fuzz/fuzz_targets/system/login_items.rs`).

/// Whether Login Items allow the launch agent whose file is `plist`, by the records in `dump`:
/// none when no record names it, or none says. Any record that's disallowed counts (a file
/// written again keeps its record and its switch).
pub(crate) fn allowed(dump: &str, plist: &str) -> Option<bool> {
    let mut said = None;
    let mut record = Record::default();
    for line in dump.lines() {
        let line = line.trim();
        if is_heading(line) {
            said = settle(said, record.allowed(plist));
            record = Record::default();
        } else if let Some((key, value)) = line.split_once(": ") {
            match key.trim_end() {
                "URL" => record.url = Some(value.trim()),
                "Disposition" => record.disposition = Some(value.trim()),
                _ => {}
            }
        }
    }
    settle(said, record.allowed(plist))
}

/// What one record names and says.
#[derive(Default)]
struct Record<'a> {
    url: Option<&'a str>,
    disposition: Option<&'a str>,
}

impl Record<'_> {
    /// Whether this record allows the agent whose file is `plist`: none when it's another's, or
    /// it doesn't say.
    fn allowed(&self, plist: &str) -> Option<bool> {
        let path = self.url?.strip_prefix("file://")?;
        if decoded(path) != plist {
            return None;
        }
        // "[enabled, disallowed, notified] (0x9)": the words in the brackets.
        let words = self.disposition?.strip_prefix('[')?.split(']').next()?;
        let words: Vec<&str> = words.split(',').map(str::trim).collect();
        if words.contains(&"disallowed") {
            Some(false)
        } else if words.contains(&"allowed") {
            Some(true)
        } else {
            None
        }
    }
}

/// What was said so far with one more record's word: a "disallowed" stays.
fn settle(said: Option<bool>, this: Option<bool>) -> Option<bool> {
    match (said, this) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), _) | (_, Some(true)) => Some(true),
        _ => None,
    }
}

/// A record's first line: `#` and its number, as `#12:`.
fn is_heading(line: &str) -> bool {
    line.strip_prefix('#').and_then(|n| n.strip_suffix(':')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A URL's path with its `%XX` escapes decoded (a malformed one kept as it is), as text.
fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = |at: usize| bytes.get(at).and_then(|h| char::from(*h).to_digit(16));
        match (b, hex(i.saturating_add(1)), hex(i.saturating_add(2))) {
            (b'%', Some(high), Some(low)) => {
                out.push(u8::try_from(high * 16 + low).unwrap_or(b'%'));
                i = i.saturating_add(3);
            }
            _ => {
                out.push(b);
                i = i.saturating_add(1);
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
