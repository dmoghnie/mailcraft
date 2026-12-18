//! A file attached to a message, read as text for MailCraft's AI: its first byte says what it is
//! (a PDF, or a Word, Excel or PowerPoint file; a PDF read by its pages, from the page its second
//! byte says), the rest is the file. Whatever it holds, reading ends without a crash and keeps no
//! more than its caps.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_mime::office;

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
});
