//! What a message's files say ([`files_text`], [`file_text`]): a text file's, a PDF's, an Office
//! file's and an OpenDocument one's read; pictures and scans marked, with no text; each file,
//! the files of a message and their text capped, junk read as no text.

use super::*;
use crate::{Draft, OutAttachment, build, pdf_fixtures};
use mailcraft_model::EmailAddress;
use mailcraft_model::search::{IndexDoc, MAX_INDEX_CHARS};

/// A message with these files (name, type, bytes).
fn with_files(files: &[(&str, &str, Vec<u8>)]) -> Vec<u8> {
    let attachments = files
        .iter()
        .map(|(name, mime, data)| OutAttachment { name: (*name).into(), mime: (*mime).into(), data: data.clone(), ..Default::default() })
        .collect();
    let d = Draft { subject: "Files".into(), body: "Here they are.".into(), attachments, ..Default::default() };
    build(&d, &EmailAddress::new("Sam", "sam@studio.example"), 1_700_000_000, "<files@studio.example>").unwrap()
}

fn page(text: &str) -> String {
    format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET")
}

fn docx(text: &str) -> Vec<u8> {
    office::tests::zip(&[("word/document.xml", &format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"))])
}

#[test]
fn each_kind_of_file_read() {
    let pdf = pdf_fixtures::text(&[&page("Invoice 4471"), &page("Total due")]);
    let ods = office::tests::zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
        (
            "content.xml",
            "<office:document-content><table:table table:name=\"Budget\"><table:table-row><table:table-cell><text:p>Rent</text:p></table:table-cell></table:table-row></table:table></office:document-content>",
        ),
    ]);
    let raw = with_files(&[
        ("notes.txt", "text/plain", b"Bring the storyboard".to_vec()),
        ("invoice.pdf", "application/pdf", pdf),
        ("plan.docx", "application/octet-stream", docx("Launch on Monday")),
        ("budget.ods", "application/vnd.oasis.opendocument.spreadsheet", ods),
        ("photo.png", "image/png", vec![0x89, b'P', b'N', b'G']),
        ("scan.pdf", "application/pdf", pdf_fixtures::scan(2)),
        ("tool.bin", "application/octet-stream", vec![0; 10]),
    ]);
    let files = files_text(&raw, &FileCaps::INDEX);
    let got: Vec<(&str, FileKind, &str, Option<usize>)> = files.iter().map(|f| (f.name.as_str(), f.kind, f.text.as_str(), f.pages)).collect();
    assert_eq!(got[0], ("notes.txt", FileKind::Text, "Bring the storyboard", None));
    assert_eq!(got[1], ("invoice.pdf", FileKind::Pdf, "Invoice 4471\n\nTotal due", Some(2)));
    assert_eq!(got[2], ("plan.docx", FileKind::Office, "Launch on Monday", None));
    assert_eq!((got[3].1, got[3].2.contains("Rent")), (FileKind::Office, true), "{:?}", got[3]);
    assert_eq!(got[4], ("photo.png", FileKind::Picture, "", None));
    assert_eq!(got[5], ("scan.pdf", FileKind::Scan, "", Some(2)));
    assert_eq!(got[6], ("tool.bin", FileKind::Other, "", None));
    assert!(files.iter().all(|f| !f.cut));
}

/// The tool reads a PDF's pages asked for, each after its number.
#[test]
fn one_file_by_its_pages() {
    let pages: Vec<String> = (1..=5).map(|n| page(&format!("Part {n}"))).collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    let raw = with_files(&[("a.txt", "text/plain", b"x".to_vec()), ("report.pdf", "application/pdf", pdf_fixtures::text(&pages))]);
    let f = file_text(&raw, 1, &FileCaps::TOOL, Pages::parse("2-3")).unwrap();
    assert_eq!(f.text, "--- page 2 ---\nPart 2\n\n--- page 3 ---\nPart 3");
    assert_eq!((f.pages, f.cut), (Some(5), true));
    let all = file_text(&raw, 1, &FileCaps::TOOL, None).unwrap();
    assert!(all.text.starts_with("--- page 1 ---\nPart 1") && all.text.ends_with("--- page 5 ---\nPart 5"), "{}", all.text);
    assert_eq!(file_text(&raw, 0, &FileCaps::TOOL, None).unwrap().text, "x");
    assert_eq!(file_text(&raw, 9, &FileCaps::TOOL, None), None);
}

#[test]
fn pages_as_people_write_them() {
    assert_eq!(Pages::parse("3"), Some(Pages { first: 3, last: 3 }));
    assert_eq!(Pages::parse(" 3 - 7 "), Some(Pages { first: 3, last: 7 }));
    assert_eq!(Pages::parse("4-"), Some(Pages { first: 4, last: usize::MAX }));
    for junk in ["", "0", "7-3", "a-b", "-3", "1-2-3"] {
        assert_eq!(Pages::parse(junk), None, "{junk}");
    }
}

/// Each file, the files read and their text together are capped; a file too big is listed,
/// unread, and so is one past the most files read.
#[test]
fn files_within_their_caps() {
    let caps = FileCaps { file_bytes: 1_000, pages: 2, chars_each: 30, files: 2, chars_all: 50, messages: false };
    let long = "word ".repeat(100);
    let raw = with_files(&[
        ("big.txt", "text/plain", vec![b'a'; 1_001]),
        ("one.txt", "text/plain", long.clone().into_bytes()),
        ("two.txt", "text/plain", long.clone().into_bytes()),
        ("three.txt", "text/plain", long.into_bytes()),
    ]);
    let files = files_text(&raw, &caps);
    let got: Vec<(FileKind, usize, bool)> = files.iter().map(|f| (f.kind, f.text.chars().count(), f.cut)).collect();
    assert_eq!(got, [(FileKind::Unread, 0, true), (FileKind::Text, 30, true), (FileKind::Text, 20, true), (FileKind::Unread, 0, true)]);
    // A PDF's pages past the most read.
    let pages: Vec<String> = (1..=4).map(|n| page(&format!("P{n}"))).collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    let raw = with_files(&[("long.pdf", "application/pdf", pdf_fixtures::text(&pages))]);
    let f = files_text(&raw, &FileCaps { file_bytes: 1 << 20, ..caps }).remove(0);
    assert_eq!((f.text.as_str(), f.pages, f.cut), ("P1\n\nP2", Some(4), true));
}

/// A file read that has no text (a scan) counts against the most files read: a message of many
/// scans has only the first few read, and nothing after them, not each one read for nothing.
#[test]
fn files_with_no_text_count_against_the_most_read() {
    let caps = FileCaps { files: 2, ..FileCaps::INDEX };
    let raw = with_files(&[
        ("one.pdf", "application/pdf", pdf_fixtures::scan(1)),
        ("two.pdf", "application/pdf", pdf_fixtures::scan(1)),
        ("three.pdf", "application/pdf", pdf_fixtures::scan(1)),
        ("notes.txt", "text/plain", b"Bring the storyboard".to_vec()),
    ]);
    let got: Vec<(FileKind, bool)> = files_text(&raw, &caps).iter().map(|f| (f.kind, f.cut)).collect();
    assert_eq!(got, [(FileKind::Scan, false), (FileKind::Scan, false), (FileKind::Unread, true), (FileKind::Unread, true)]);
    // Attached messages, which the index reads with the message's own text, aren't read here:
    // they count for nothing.
    let forwarded = b"From: ana@studio.example\r\nSubject: Fwd\r\n\r\nForwarded".to_vec();
    let raw = with_files(&[
        ("one.eml", "message/rfc822", forwarded.clone()),
        ("two.eml", "message/rfc822", forwarded.clone()),
        ("three.eml", "message/rfc822", forwarded),
        ("notes.txt", "text/plain", b"Bring the storyboard".to_vec()),
    ]);
    let notes = files_text(&raw, &caps).into_iter().find(|f| f.name == "notes.txt").unwrap();
    assert_eq!((notes.kind, notes.text.as_str()), (FileKind::Text, "Bring the storyboard"));
}

/// Junk in a file of each kind is no text, never a panic.
#[test]
fn junk_files_are_no_text() {
    let raw = with_files(&[
        ("bad.pdf", "application/pdf", b"%PDF-1.4 junk".to_vec()),
        ("bad.docx", "", b"PK\x03\x04 junk".to_vec()),
        ("bad.odt", "", b"not a zip".to_vec()),
        ("bad.xlsx", "", docx("x")[..20].to_vec()),
    ]);
    for f in files_text(&raw, &FileCaps::INDEX) {
        assert_eq!((f.kind, f.text.as_str()), (FileKind::Other, ""), "{}", f.name);
    }
    assert!(files_text(b"", &FileCaps::INDEX).is_empty());
    assert!(files_text(b"not mail at all", &FileCaps::INDEX).is_empty());
}

/// A picture the message's text shows isn't a file.
#[test]
fn pictures_the_text_shows_are_left_out() {
    let picture = crate::InlinePicture { cid: "logo@studio.example".into(), name: "logo.png".into(), mime: "image/png".into(), data: vec![1, 2, 3] };
    let d = Draft {
        subject: "Logo".into(),
        body: "Hi".into(),
        html: Some("<p>Hi <img src=\"cid:logo@studio.example\"></p>".into()),
        inline: vec![picture],
        attachments: vec![OutAttachment { name: "a.txt".into(), mime: "text/plain".into(), data: b"Agenda".to_vec(), ..Default::default() }],
        ..Default::default()
    };
    let raw = build(&d, &EmailAddress::new("Sam", "sam@studio.example"), 1_700_000_000, "<logo@studio.example>").unwrap();
    let files = files_text(&raw, &FileCaps::INDEX);
    assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.txt"]);
}

/// Search's text with the files' after the message's own, each after its name; the message's
/// own text alone says whether it has text.
#[test]
fn the_index_reads_the_files_text_after_the_messages() {
    let raw = with_files(&[
        ("invoice.pdf", "application/pdf", pdf_fixtures::text(&[&page("Invoice 4471")])),
        ("plan.docx", "", docx("Launch on Monday")),
        ("scan.pdf", "application/pdf", pdf_fixtures::scan(1)),
    ]);
    let cheap = super::super::index_doc(&raw);
    let doc = super::super::index_doc_with_files(&raw);
    assert!(!cheap.files_read && !cheap.text.contains("4471"));
    assert_eq!(doc.text, format!("{}\n[File: invoice.pdf]\nInvoice 4471\n[File: plan.docx]\nLaunch on Monday", cheap.text));
    assert!(doc.files_read && doc.has_text && !doc.truncated);
    assert_eq!((doc.names, doc.files), (cheap.names, cheap.files));
    // A message without files is read as cheaply, and says so.
    let plain = b"From: ana@studio.example\r\nSubject: Hi\r\n\r\nJust text";
    assert_eq!(super::super::index_doc_with_files(plain), IndexDoc { files_read: true, ..super::super::index_doc(plain) });
}

/// The files' text fits in what search keeps of a message: ten files read at most, 100k
/// characters of each and 400k of all.
#[test]
fn the_files_text_is_capped_with_the_messages() {
    let doc = |count: usize, words: usize| {
        let files: Vec<(String, Vec<u8>)> = (0..count).map(|i| (format!("f{i}.txt"), "word ".repeat(words).into_bytes())).collect();
        let files: Vec<(&str, &str, Vec<u8>)> = files.iter().map(|(n, d)| (n.as_str(), "text/plain", d.clone())).collect();
        super::super::index_doc_with_files(&with_files(&files))
    };
    assert_eq!(doc(12, 10).text.matches("[File: ").count(), 10, "ten files read at most");
    let long = doc(6, 30_000);
    assert_eq!(long.text.matches("[File: ").count(), 4, "400k characters in all");
    assert_eq!(long.text.matches("word").count(), 4 * 20_000, "100k characters of each");
    assert!(long.text.chars().count() <= MAX_INDEX_CHARS);
}

/// A file that isn't a message's (one on disk) is read by its name, as a message's is: a PDF by
/// its pages, a picture and a scan marked with no text, one too big unread, junk as no text.
#[test]
fn a_file_of_no_message_read_by_its_name() {
    let pdf = pdf_fixtures::text(&[&page("Statement 197299"), &page("Balance due")]);
    let f = loose_file_text("statement.pdf", "", &pdf, &FileCaps::INDEX, None);
    assert_eq!((f.kind, f.text.as_str(), f.pages, f.size, f.cut), (FileKind::Pdf, "Statement 197299\n\nBalance due", Some(2), pdf.len(), false));
    assert_eq!(f.mime, "application/pdf");
    let paged = loose_file_text("statement.pdf", "", &pdf, &FileCaps::TOOL, Pages::parse("2"));
    assert_eq!(paged.text, "--- page 2 ---\nBalance due");
    let word = loose_file_text("plan.docx", "", &docx("Launch on Monday"), &FileCaps::INDEX, None);
    assert_eq!((word.kind, word.text.as_str()), (FileKind::Office, "Launch on Monday"));
    assert_eq!(loose_file_text("notes.txt", "text/plain", b"Bring the storyboard", &FileCaps::INDEX, None).text, "Bring the storyboard");
    assert_eq!(loose_file_text("photo.png", "", &[0x89, b'P', b'N', b'G'], &FileCaps::INDEX, None).kind, FileKind::Picture);
    assert_eq!(loose_file_text("scan.pdf", "", &pdf_fixtures::scan(2), &FileCaps::INDEX, None).kind, FileKind::Scan);
    let small = FileCaps { file_bytes: 10, chars_each: 5, ..FileCaps::INDEX };
    let big = loose_file_text("big.txt", "", &[b'a'; 11], &small, None);
    assert_eq!((big.kind, big.cut, big.text.as_str()), (FileKind::Unread, true, ""));
    let cut = loose_file_text("long.txt", "", b"abcdefgh", &small, None);
    assert_eq!((cut.text.as_str(), cut.cut), ("abcde", true));
    assert_eq!(loose_file_text("junk.pdf", "", b"%PDF-1.4 not really", &FileCaps::INDEX, None).text, "");
}
