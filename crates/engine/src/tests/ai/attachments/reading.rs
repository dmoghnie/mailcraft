//! The assistant reads what a message's files say (`read_file`): read_message lists them by
//! number; a text, Office or PDF file's text comes back fenced as mail is, a PDF by its pages,
//! a long one a piece at a time; a scan and a picture say they have no text; an account whose
//! mail may not go to the model is refused. The tool is loaded when wanted, never told at first.

use super::super::assistant::{calls, id_of, question, send, unfenced};
use super::*;

/// The proof's message read: its files listed by number, type and size, for read_file.
#[test]
fn read_message_lists_files_by_number() {
    let mut s = ready("ai-read-file-listed");
    let proof = id_of(&s, PROOF);
    let c = send(&mut s, None, "What's in the proof?");
    assert!(s.assistant_tool(&c, "read_file").is_some(), "it may read files");
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name == "read_file"), "loaded when wanted");
    let load = asked.tools.iter().find(|t| t.name == "load_tools").expect("load_tools");
    assert!(load.description.contains("- read_file: Read what a file attached to a message says"), "{}", load.description);
    calls(&mut s, q, "", &[("read_message", json!({"id": proof}))]);
    let (_, asked) = question(&mut s);
    let read = unfenced(&asked.turns.last().unwrap().results[0].content).to_string();
    assert!(read.contains("[Files (number · name · type · size): read_file reads one, look_at_files looks at pictures and PDFs' pages]"), "{read}");
    assert!(read.contains("0 · proof-notes.txt · text/plain · "), "{read}");
    assert!(read.contains(" · order-4471.xlsx · "), "{read}");
}

/// A text file's and a workbook's text, fenced as mail is; the run names the message, so the
/// chat holds its account.
#[test]
fn a_files_text_is_read() {
    let mut s = ready("ai-read-file-text");
    let proof = id_of(&s, PROOF);
    let (_, notes) = file(&mut s, PROOF, "proof-notes.txt");
    let (_, sheet) = file(&mut s, PROOF, "order-4471.xlsx");
    send(&mut s, None, "Read the notes and the order");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("read_file", json!({"id": proof, "file": notes})), ("read_file", json!({"id": proof, "file": sheet}))]);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results[0].content.starts_with("<<mail-"), "fenced as mail: {}", results[0].content);
    let text = unfenced(&results[0].content);
    assert!(text.contains("Name: proof-notes.txt\nType: text/plain") && text.contains("Paper: 170 gsm matte"), "{text}");
    let sheet = unfenced(&results[1].content);
    assert!(!results[1].error && sheet.contains("Name: order-4471.xlsx") && sheet.contains("Sheet "), "{sheet}");
}

/// A PDF of five pages read by the pages asked for, each after its number; a long text a piece
/// at a time, the next piece where the last said.
#[test]
fn a_pdf_by_its_pages_and_a_long_text_by_pieces() {
    let mut s = ready("ai-read-file-pages");
    let line = |n: usize, k: usize| format!("BT /F1 12 Tf 72 {} Td (Clause {n} line {k} of the contract) Tj ET", 700 - 20 * k);
    let pages: Vec<String> = (1..=5).map(|n| (1..=10).map(|k| line(n, k)).collect::<Vec<_>>().join("\n")).collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    let index = scan_arrives(&mut s, mailcraft_mime::pdf_fixtures::text(&pages));
    let id = s.reading.as_ref().unwrap().key.to_id();
    send(&mut s, None, "What do pages 2 to 3 say?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("read_file", json!({"id": id, "file": index, "pages": "2-3"}))]);
    let (q, asked) = question(&mut s);
    let text = unfenced(&asked.turns.last().unwrap().results[0].content).to_string();
    assert!(text.contains("Pages: 5") && text.contains("--- page 2 ---\nClause 2 line 1 of the contract\nClause 2 line 2"), "{text}");
    assert!(text.contains("--- page 3 ---\nClause 3 line 1") && !text.contains("Clause 4") && text.contains("[The rest wasn't read"), "{text}");
    // A piece at a time: 500 characters, then from where it said.
    calls(&mut s, q, "", &[("read_file", json!({"id": id, "file": index, "max_chars": 500}))]);
    let (q, asked) = question(&mut s);
    let text = unfenced(&asked.turns.last().unwrap().results[0].content).to_string();
    assert!(text.contains("--- page 1 ---\nClause 1 line 1") && text.contains("[More: call again with offset 500.]"), "{text}");
    assert!(!text.contains("Clause 5"), "{text}");
    calls(&mut s, q, "", &[("read_file", json!({"id": id, "file": index, "max_chars": 40000, "offset": 500}))]);
    let (q, asked) = question(&mut s);
    let text = unfenced(&asked.turns.last().unwrap().results[0].content).to_string();
    assert!(!text.contains("--- page 1 ---") && text.contains("Clause 5 line 10 of the contract\n</file>"), "the rest: {text}");
    calls(&mut s, q, "", &[("read_file", json!({"id": id, "file": index, "max_chars": 500, "pages": "seven"}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("`pages` is a page or pages"), "{}", r.content);
}

/// A scanned PDF and a picture have no text, said so; a file the message hasn't is an error.
#[test]
fn scans_and_pictures_have_no_text() {
    let mut s = ready("ai-read-file-scan");
    let index = scan_arrives(&mut s, mailcraft_mime::pdf_fixtures::scan(2));
    let scan = s.reading.as_ref().unwrap().key.to_id();
    let story = id_of(&s, STORYBOARD);
    let (_, picture) = file(&mut s, STORYBOARD, "colour-key.png");
    send(&mut s, None, "What's in them?");
    let (q, _) = question(&mut s);
    let read = [
        ("read_file", json!({"id": scan, "file": index})),
        ("read_file", json!({"id": story, "file": picture})),
        ("read_file", json!({"id": story, "file": 99})),
    ];
    calls(&mut s, q, "", &read);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(unfenced(&results[0].content).contains("It's a scanned PDF of 2 pages: its pages are pictures"), "{}", results[0].content);
    assert!(unfenced(&results[1].content).contains("It's a picture: it has no text to read."), "{}", results[1].content);
    assert!(results[2].error && results[2].content.contains("no file 99"), "{}", results[2].content);
}

/// An account whose mail may not go to the model: refused, and nothing of it is read.
#[test]
fn an_account_off_for_the_model_is_refused() {
    let mut s = ready("ai-read-file-off");
    let proof = id_of(&s, PROOF);
    let (_, notes) = file(&mut s, PROOF, "proof-notes.txt");
    send(&mut s, None, "Read the notes");
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("read_file", json!({"id": proof, "file": notes}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("may not go to") && !r.content.contains("170 gsm"), "nothing of it read: {}", r.content);
}
