//! A PDF's text as MailCraft's AI reads it: words and lines from where the glyphs are drawn, a
//! standard font's text read without the font in the file, pages apart; junk, a PDF without
//! text and a file too big give none.

use super::*;

use super::fixtures::text as pdf;

#[test]
fn words_and_lines_from_where_the_glyphs_are() {
    // Two words drawn apart on one line, a third on the next line; a word drawn glyph by glyph.
    let page = "BT /F1 12 Tf 72 700 Td (Invoice) Tj 60 0 Td (4471) Tj ET\nBT /F1 12 Tf 72 680 Td (Total: 1,200 EUR) Tj ET\nBT /F1 12 Tf 72 660 Td [(Pa) 0 (id)] TJ ET";
    assert_eq!(pdf_text(&pdf(&[page])).as_deref(), Some("Invoice 4471\nTotal: 1,200 EUR\nPaid"));
}

#[test]
fn pages_are_apart() {
    let one = "BT /F1 12 Tf 72 700 Td (First) Tj ET";
    let two = "BT /F1 12 Tf 72 700 Td (Second) Tj ET";
    assert_eq!(pdf_text(&pdf(&[one, two])).as_deref(), Some("First\n\nSecond"));
}

#[test]
fn junk_a_scan_and_too_much_give_none() {
    assert_eq!(pdf_text(b"not a pdf"), None);
    assert_eq!(pdf_text(&pdf(&["0 0 m 100 100 l S"])), None, "drawing, no text");
    assert_eq!(pdf_text(&vec![b' '; MAX_FILE + 1]), None);
}

#[test]
fn the_text_kept_is_capped() {
    let line = "BT /F1 1 Tf 0 0 Td (0123456789012345678901234567890123456789) Tj ET\n";
    let page = line.repeat(500);
    let pages: Vec<&str> = std::iter::repeat_n(page.as_str(), 30).collect();
    let text = pdf_text(&pdf(&pages)).unwrap();
    assert_eq!(text.chars().count(), MAX_CHARS);
}

/// A scan's PDF has pictures and no text.
#[test]
fn a_scan_has_no_text() {
    assert_eq!(pdf_text(&super::fixtures::scan(3)), None);
}

/// Pages read from where asked, as many as asked: each page's text apart, the count of all.
#[test]
fn pages_from_where_asked() {
    let pages: Vec<String> = (1..=6).map(|n| format!("BT /F1 12 Tf 72 700 Td (Page {n}) Tj ET")).collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    let file = pdf(&pages);
    let read = pdf_text_pages(&file, 2, 3, MAX_CHARS).unwrap();
    assert_eq!(read.pages, ["Page 3", "Page 4", "Page 5"]);
    assert_eq!(read.total, 6);
    assert!(read.cut, "page 6 is left");
    let all = pdf_text_pages(&file, 0, 100, MAX_CHARS).unwrap();
    assert_eq!((all.pages.len(), all.cut), (6, false));
    assert!(pdf_text_pages(&file, 10, 3, MAX_CHARS).unwrap().pages.is_empty(), "past the last page");
}

/// The characters kept are capped across pages; a scan's pages are there, empty.
#[test]
fn pages_within_their_caps() {
    let line = "BT /F1 12 Tf 72 700 Td (0123456789) Tj ET";
    let read = pdf_text_pages(&pdf(&[line, line, line]), 0, 10, 15).unwrap();
    assert_eq!(read.pages, ["0123456789", "01234"], "none read past the cap");
    assert!(read.cut);
    let scan = pdf_text_pages(&super::fixtures::scan(2), 0, 10, 100).unwrap();
    assert_eq!((scan.pages, scan.total), (vec![String::new(), String::new()], 2));
    assert_eq!(pdf_text_pages(b"junk", 0, 10, 100), None);
}
