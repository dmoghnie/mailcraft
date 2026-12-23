//! A file attached to a message, read as text for MailCraft's AI: its first byte says what it is
//! (a PDF, or a Word, Excel or PowerPoint file; a PDF read by its pages, from the page its second
//! byte says), the rest is the file. Whatever it holds, reading ends without a crash and keeps no
//! more than its caps. The same file is read as one in a folder granted to MailCraft's AI is,
//! by its name (`loose_file_text`, fork issue 213), within its own caps.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_mime::{FileCaps, office};

fuzz_target!(|data: &[u8]| {
    let Some((kind, file)) = data.split_first() else { return };
    let text = match kind % 5 {
        0 => mailcraft_mime::pdf_text(file),
        4 => {
            let Some((first, file)) = file.split_first() else { return };
            let read = mailcraft_mime::pdf_text_pages(file, usize::from(*first % 8), 3, 1_000);
            assert!(read.as_ref().is_none_or(|r| r.pages.len() <= 3 && r.pages.iter().map(|p| p.chars().count()).sum::<usize>() <= 1_000));
            read.map(|r| r.pages.join("\n"))
        }
        1 => office::preview("a.docx", "", file).map(|p| p.text()),
        2 => office::preview("a.xlsx", "", file).map(|p| p.text()),
        _ => office::preview("a.pptx", "", file).map(|p| p.text()),
    };
    assert!(text.is_none_or(|t| t.chars().count() <= 4_000_000));
    // As a file on disk, read by its name for the documents' index.
    let name = ["a.pdf", "a.docx", "a.xlsx", "a.pptx", "a.pdf"].get(usize::from(kind % 5)).copied().unwrap_or("a.pdf");
    let caps = FileCaps { file_bytes: 1 << 20, pages: 3, chars_each: 1_000, files: 1, chars_all: 1_000, messages: false };
    let read = mailcraft_mime::loose_file_text(name, "", file, &caps, None);
    assert!(read.text.chars().count() <= 1_000 && read.size == file.len());
});
