//! What a message's files say, as text: a text file's, a PDF's (by its pages), a Word, Excel,
//! PowerPoint or OpenDocument file's. A walk over the message's files with the readers the
//! reading pane and MailCraft's AI already use ([`pdf_text_pages`], [`office::preview`]); no
//! parser of its own. Pictures and scans have no text: they're listed, marked so. Everything
//! here comes from mail, so each file, its pages and its text, and the files read of one message
//! are capped ([`FileCaps`]), and a reader's panic is caught and comes back as no text.

use super::*;
use super::{office, pdf_text::pdf_text_pages};

#[cfg(test)]
mod tests;

/// How much of a message's files is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileCaps {
    /// The biggest file read, in bytes: a bigger one is listed, unread.
    pub file_bytes: usize,
    /// The most pages of a PDF read.
    pub pages: usize,
    /// The most characters kept of one file.
    pub chars_each: usize,
    /// The most files read: those past it are listed, unread.
    pub files: usize,
    /// The most characters kept of all the files together.
    pub chars_all: usize,
    /// An attached message's text is read too (search reads it with the message's own).
    pub messages: bool,
}

impl FileCaps {
    /// For search's index: done for every message with files kept here, so it stays small.
    pub const INDEX: FileCaps = FileCaps { file_bytes: 20 << 20, pages: 50, chars_each: 100_000, files: 10, chars_all: 400_000, messages: false };
    /// For one file the assistant reads, as MailCraft's AI reads a file for its summary.
    pub const TOOL: FileCaps = FileCaps { file_bytes: 64 << 20, pages: 300, chars_each: 400_000, files: 1, chars_all: 400_000, messages: true };
}

/// What kind of file it is, for its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A text file (HTML as text).
    Text,
    /// A PDF with text.
    Pdf,
    /// A Word, Excel, PowerPoint or OpenDocument file.
    Office,
    /// An attached message.
    Message,
    /// A picture: no text to read (a model that sees pictures may look at it).
    Picture,
    /// A PDF with no text, as a scan is: its pages are pictures.
    Scan,
    /// One too big to read here, or past the most files read.
    Unread,
    /// A kind of file with no text to read, or one that couldn't be read.
    Other,
}

impl FileKind {
    /// What it's called, in a line.
    pub fn name(self) -> &'static str {
        match self {
            FileKind::Text => "text",
            FileKind::Pdf => "PDF",
            FileKind::Office => "document",
            FileKind::Message => "message",
            FileKind::Picture => "picture",
            FileKind::Scan => "scanned PDF",
            FileKind::Unread => "not read",
            FileKind::Other => "file",
        }
    }
}

/// A file of a message and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileText {
    /// Its place among the message's attachments ([`attachment_data`]'s index).
    pub index: usize,
    pub name: String,
    pub mime: String,
    /// Its size, in bytes.
    pub size: usize,
    pub kind: FileKind,
    /// What it says (empty for a picture, a scan, one unread); a PDF's pages a blank line apart,
    /// or, read by pages ([`file_text`]), each after a `--- page N ---` line.
    pub text: String,
    /// A PDF's pages, all of them.
    pub pages: Option<usize>,
    /// Some of it was left out: pages, or text past the caps.
    pub cut: bool,
}

/// Pages of a PDF to read: the first (1: the first page) and the last, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pages {
    pub first: usize,
    pub last: usize,
}

impl Pages {
    /// Pages written as a person writes them: `3`, `3-7`, `3-` (to the end); none for anything
    /// else, or a page before the first.
    pub fn parse(s: &str) -> Option<Pages> {
        let s = s.trim();
        let number = |t: &str| t.trim().parse::<usize>().ok().filter(|n| *n >= 1);
        let (first, last) = match s.split_once('-') {
            Some((a, b)) if b.trim().is_empty() => (number(a)?, usize::MAX),
            Some((a, b)) => (number(a)?, number(b)?),
            None => (number(s)?, number(s)?),
        };
        (first <= last).then_some(Pages { first, last })
    }
}

/// The files of `raw` (those the paperclip counts: not a picture its text shows) and what each
/// says, as `caps` allow: the first [`FileCaps::files`] files read, each to
/// [`FileCaps::chars_each`], all to [`FileCaps::chars_all`]. A file read counts whether it had
/// text or not (a scan, junk): reading is what costs, so a message of a thousand scans has ten
/// read, not all of them. Never panics.
pub fn files_text(raw: &[u8], caps: &FileCaps) -> Vec<FileText> {
    let raw = &*readable_headers(raw);
    let Some(m) = MessageParser::default().parse(raw) else { return Vec::new() };
    let html = || m.html_body().filter(|p| matches!(p.kind(), PartKind::Html)).filter_map(|p| p.text()).collect::<Vec<_>>().join("\n");
    let refs = HtmlRefs::new(&html);
    let mut out = Vec::new();
    let (mut read, mut chars) = (0usize, 0usize);
    for a in attached(&m).0 {
        let shown = match &a.part {
            Some(p) => {
                smime::is_smime_part(&a.info.mime, p.attachment_name().unwrap_or_default())
                    || may_be_shown(*p).is_some_and(|(cid, location)| refs.shows(cid, location))
            }
            None => a.info.inline,
        };
        if shown {
            continue;
        }
        let room = caps.chars_each.min(caps.chars_all.saturating_sub(chars));
        let mut file = if read < caps.files && room > 0 {
            one(&a.info, &a.data, caps, None, room)
        } else {
            listed(&a.info, if kind_of(&a.info.mime, &a.info.name) == AttachmentKind::Image { FileKind::Picture } else { FileKind::Unread })
        };
        // A picture, a file too big to read and an attached message left to the message's own
        // reading were never read.
        let unread = matches!(file.kind, FileKind::Picture | FileKind::Unread) || (file.kind == FileKind::Message && !caps.messages);
        if !unread {
            read += 1;
        }
        if !file.text.is_empty() {
            chars = chars.saturating_add(file.text.chars().count());
        } else if file.kind == FileKind::Unread {
            file.cut = true;
        }
        out.push(file);
    }
    out
}

/// File `index` of `raw` and what it says, as `caps` allow; a PDF's `pages` alone, each after a
/// `--- page N ---` line (all of them, to [`FileCaps::pages`], when none are given). None when
/// the message has no such file. Never panics.
pub fn file_text(raw: &[u8], index: usize, caps: &FileCaps, pages: Option<Pages>) -> Option<FileText> {
    let m = MessageParser::default().parse(raw)?;
    let a = attached(&m).0.into_iter().find(|a| a.info.index == index)?;
    let pages = pages.unwrap_or(Pages { first: 1, last: usize::MAX });
    Some(one(&a.info, &a.data, caps, Some(pages), caps.chars_each.min(caps.chars_all)))
}

/// What a file that isn't a message's says (one on disk, in a folder the person granted
/// MailCraft's AI), as `caps` allow: read by its name and `mime` (empty: by its name alone) with
/// the readers a message's files are read with, a PDF's `pages` alone when given, each after a
/// `--- page N ---` line. Its `index` is 0. Never panics.
pub fn loose_file_text(name: &str, mime: &str, data: &[u8], caps: &FileCaps, pages: Option<Pages>) -> FileText {
    let mime = if mime.trim().is_empty() { super::mime_from_name(name) } else { mime.trim() };
    let info = AttachmentInfo {
        index: 0,
        name: name.to_string(),
        mime: mime.to_string(),
        size: data.len(),
        inline: false,
        content_id: None,
        content_location: None,
    };
    one(&info, data, caps, pages, caps.chars_each.min(caps.chars_all))
}

/// A file listed with no text.
fn listed(info: &AttachmentInfo, kind: FileKind) -> FileText {
    FileText {
        index: info.index,
        name: info.name.clone(),
        mime: info.mime.clone(),
        size: info.size,
        kind,
        text: String::new(),
        pages: None,
        cut: false,
    }
}

/// What one file says, to `room` characters: a PDF's pages marked when `marked` gives which.
fn one(info: &AttachmentInfo, data: &[u8], caps: &FileCaps, marked: Option<Pages>, room: usize) -> FileText {
    let (mime, name) = (info.mime.as_str(), info.name.as_str());
    let picture = kind_of(mime, name) == AttachmentKind::Image;
    if picture {
        return listed(info, FileKind::Picture);
    }
    if data.len() > caps.file_bytes {
        return FileText { cut: true, ..listed(info, FileKind::Unread) };
    }
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reading(info, data, caps, marked, room)));
    let (kind, text, pages, cut) = read.unwrap_or((FileKind::Other, String::new(), None, false));
    let (text, cut_here) = cut_to(&text, room);
    FileText { kind, text, pages, cut: cut || cut_here, ..listed(info, kind) }
}

/// The kind of file it is, its text, its pages and whether some was left out.
fn reading(info: &AttachmentInfo, data: &[u8], caps: &FileCaps, marked: Option<Pages>, room: usize) -> (FileKind, String, Option<usize>, bool) {
    let (mime, name) = (info.mime.as_str(), info.name.as_str());
    match text_preview_kind(mime, name) {
        Some("message") if caps.messages => {
            let text = crate::parse(data).map(|p| p.text).unwrap_or_default();
            return (FileKind::Message, text, None, false);
        }
        Some("message") => return (FileKind::Message, String::new(), None, false),
        Some(_) => {
            let (text, cut) = text_of(mime, name, data, room);
            return (FileKind::Text, text, None, cut);
        }
        None => {}
    }
    if kind_of(mime, name) == AttachmentKind::Pdf {
        let (first, last) = marked.map_or((1, usize::MAX), |p| (p.first, p.last));
        let most = last.saturating_sub(first).saturating_add(1).min(caps.pages);
        let Some(pdf) = pdf_text_pages(data, first.saturating_sub(1), most, room) else { return (FileKind::Other, String::new(), None, false) };
        if pdf.pages.iter().all(|p| p.trim().is_empty()) {
            // No text on the pages read: a scan, when it's the whole of it.
            let kind = if first <= 1 && pdf.total > 0 { FileKind::Scan } else { FileKind::Pdf };
            return (kind, String::new(), Some(pdf.total), pdf.cut);
        }
        let text = match marked {
            Some(p) => pdf
                .pages
                .iter()
                .enumerate()
                .map(|(i, t)| format!("--- page {} ---\n{}", p.first.saturating_add(i), t.trim()))
                .collect::<Vec<_>>()
                .join("\n\n"),
            None => pdf.pages.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n"),
        };
        return (FileKind::Pdf, text, Some(pdf.total), pdf.cut);
    }
    match office::preview(name, mime, data) {
        Some(p) => (FileKind::Office, p.text(), None, false),
        None => (FileKind::Other, String::new(), None, false),
    }
}

/// A text file's text: read lossily as UTF-8 (as [`attachment_text`] reads it), HTML as text;
/// plain text read to a few times `room` bytes at most, HTML to [`HTML_MAX`]. Whether some was
/// left unread.
fn text_of(mime: &str, name: &str, data: &[u8], room: usize) -> (String, bool) {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let html = mime.eq_ignore_ascii_case("text/html") || ext == "html" || ext == "htm";
    let most = if html { HTML_MAX } else { room.saturating_mul(4).max(1024) };
    let read = data.get(..most.min(data.len())).unwrap_or_default();
    let text = String::from_utf8_lossy(read);
    let text = if html { html_to_text(&text) } else { text.into_owned() };
    (text, read.len() < data.len())
}

/// `text` to `most` characters; whether it was cut.
fn cut_to(text: &str, most: usize) -> (String, bool) {
    match text.char_indices().nth(most) {
        Some((at, _)) => (text.get(..at).unwrap_or_default().to_string(), true),
        None => (text.to_string(), false),
    }
}
