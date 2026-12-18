//! A message source read for search with its files' text: its files decoded and read (text, PDF,
//! Word, Excel, PowerPoint, OpenDocument) within the index's caps, and one file read by its pages
//! as the assistant's `read_file` reads it. Whatever it holds, reading ends without a crash and
//! keeps no more than its caps.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_mime::{FileCaps, FileKind, Pages, file_text, files_text, index_doc_with_files};
use mailcraft_model::search::MAX_INDEX_CHARS;

fuzz_target!(|raw: &[u8]| {
    let doc = index_doc_with_files(raw);
    assert!(doc.text.chars().count() <= MAX_INDEX_CHARS && doc.files_read);
    let caps = FileCaps::INDEX;
    let files = files_text(raw, &caps);
    // Every file read counts, with text or not (a scan, junk): pictures, files too big and
    // attached messages (read with the message's own text) are never read here.
    assert!(files.iter().filter(|f| !matches!(f.kind, FileKind::Picture | FileKind::Unread | FileKind::Message)).count() <= caps.files);
    assert!(files.iter().all(|f| f.text.chars().count() <= caps.chars_each));
    assert!(files.iter().map(|f| f.text.chars().count()).sum::<usize>() <= caps.chars_all);
    let tool = FileCaps { file_bytes: 1 << 20, pages: 3, chars_each: 10_000, chars_all: 10_000, ..FileCaps::TOOL };
    for f in files.iter().take(3) {
        let read = file_text(raw, f.index, &tool, Pages::parse("2-"));
        assert!(read.is_none_or(|r| r.text.chars().count() <= 10_000));
    }
});
