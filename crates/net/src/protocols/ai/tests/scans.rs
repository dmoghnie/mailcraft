//! A scanned PDF sent as pictures of its pages: its first five drawn as JPEGs, a question saying
//! how many were left out, each server sent them as it takes pictures; one that can't be drawn
//! is never sent, and says why.

use super::*;
use mailcraft_model::{AI_PDF, AiImage};

fn with_pdf(data: &[u8]) -> AiChat {
    let mut turn = AiTurn::user("What's in it?");
    turn.images = vec![AiImage { media_type: AI_PDF.into(), base64: mailcraft_model::encoding::base64::encode(data) }];
    AiChat { turns: vec![turn], ..chat() }
}

/// The last message `api`'s server was sent for `chat`, and how many requests it saw.
fn sent(api: AiApi, chat: &AiChat) -> (Value, usize) {
    let server = ModelServer::start();
    let _ = ask(&endpoint(&server, api), None, chat);
    let seen = server.seen();
    let body = seen.first().map(|r| r.body.clone()).unwrap_or_default();
    (body["messages"].as_array().and_then(|m| m.last()).cloned().unwrap_or_default(), seen.len())
}

#[test]
fn a_scans_first_pages_are_drawn_as_pictures() {
    let (pages, count) = pdf_pages(&mailcraft_mime::pdf_fixtures::scan(7), PDF_PAGES_MOST).unwrap();
    assert_eq!((pages.len(), count), (5, 7));
    let page = image::load_from_memory_with_format(&pages[0], image::ImageFormat::Jpeg).unwrap().to_luma8();
    // 100 × 50 points, drawn at four times their size (no more), its stripes dark to light.
    assert_eq!(page.dimensions(), (400, 200));
    // Its stripes, dark to light (the fixture's greys 32, 96 and 126), JPEG's losses aside.
    for (x, grey) in [(10, 32), (200, 96), (390, 126)] {
        assert!(page.get_pixel(x, 100)[0].abs_diff(grey) <= 4, "at {x}: {:?}", page.get_pixel(x, 100));
    }
    assert_eq!(pdf_pages(b"not a PDF", 5), None);
    assert_eq!(pdf_pages(b"%PDF-1.4\nnothing else", 5), None);
}

#[test]
fn each_server_is_sent_the_pages_as_pictures() {
    let (m, _) = sent(AiApi::OpenAi, &with_pdf(&mailcraft_mime::pdf_fixtures::scan(7)));
    let parts = m["content"].as_array().cloned().unwrap_or_default();
    let text = parts.first().and_then(|p| p["text"].as_str()).unwrap_or_default();
    assert!(text.starts_with("What's in it?") && text.ends_with("(Only the PDF's first 5 pages of 7 are shown.)"), "{text}");
    let urls: Vec<&str> = parts.iter().filter_map(|p| p["image_url"]["url"].as_str()).collect();
    assert_eq!(urls.len(), 5);
    assert!(urls.iter().all(|u| u.starts_with("data:image/jpeg;base64,/9j/")), "JPEGs");
    let (m, _) = sent(AiApi::Ollama, &with_pdf(&mailcraft_mime::pdf_fixtures::scan(2)));
    assert_eq!((m["content"].as_str(), m["images"].as_array().map(Vec::len)), (Some("What's in it?"), Some(2)), "all of a short one, said as asked");
}

#[test]
fn a_pdf_that_cant_be_drawn_isnt_sent() {
    let server = ModelServer::start();
    let e = ask(&endpoint(&server, AiApi::Anthropic), None, &with_pdf(b"%PDF-1.7\n1 0 obj damaged")).unwrap_err();
    assert!(e.to_string().contains("the PDF's pages couldn't be drawn"), "{e}");
    assert!(server.seen().is_empty(), "nothing sent");
}

/// The fuzz target's seed is the fixture's scan, drawn whole; cut short or with a byte changed
/// throughout (the fuzz target goes further), it's drawn or not, never a crash.
#[test]
fn the_seed_draws_and_damage_never_panics() {
    let seed = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/seeds/pdf_pages/scan")).unwrap();
    assert_eq!(seed, mailcraft_mime::pdf_fixtures::scan(3), "the seed is the fixture");
    assert_eq!(pdf_pages(&seed, 2).map(|(p, n)| (p.len(), n)), Some((2, 3)));
    for at in (0..seed.len()).step_by(16) {
        let _ = pdf_pages(&seed[..at], 2);
        let mut changed = seed.clone();
        changed[at] ^= 0x5a;
        let _ = pdf_pages(&changed, 2);
    }
}
