//! Pictures sent with a question, each server told of them in its own words: OpenAI's format as
//! parts of the content, Anthropic's as image blocks before the text, Ollama's as a list beside
//! it; a question without pictures is sent as text, as before. A picture too big for a model is
//! drawn smaller; a question carries at most 20 pictures, a PDF's pages counted, and a PDF's
//! pages are those it names.

use super::*;
use crate::ai::{Fitted, fit_picture};
use mailcraft_model::job::{PICTURE_FILE_MOST, PICTURES_MOST};
use mailcraft_model::{AiImage, AiPages};

const PNG: &str = "iVBORw0KGgo=";

/// The request `api`'s server saw for `chat`.
fn sent(api: AiApi, chat: &AiChat) -> Value {
    let server = ModelServer::start();
    let _ = ask(&endpoint(&server, api), None, chat);
    server.seen().first().map(|r| r.body.clone()).unwrap_or_default()
}

fn with_picture() -> AiChat {
    let mut turn = AiTurn::user("What does it show?");
    turn.images = vec![AiImage { media_type: "image/png".into(), base64: PNG.into(), pages: None }];
    AiChat { turns: vec![turn], ..chat() }
}

/// The last message the server was sent.
fn last(b: &Value) -> Value {
    b["messages"].as_array().and_then(|m| m.last()).cloned().unwrap_or_default()
}

#[test]
fn openais_format_sends_a_picture_as_a_part_of_the_content() {
    let m = last(&sent(AiApi::OpenAi, &with_picture()));
    assert_eq!(
        m["content"],
        json!([{"type": "text", "text": "What does it show?"}, {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{PNG}")}}]),
        "{m}"
    );
    assert_eq!(last(&sent(AiApi::OpenAi, &chat()))["content"], "hello", "text alone, as before");
}

#[test]
fn anthropics_format_sends_a_picture_as_a_block_before_the_text() {
    let m = last(&sent(AiApi::Anthropic, &with_picture()));
    assert_eq!(
        m["content"],
        json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": PNG}}, {"type": "text", "text": "What does it show?"}]),
        "{m}"
    );
    let plain = &last(&sent(AiApi::Anthropic, &chat()))["content"];
    assert_eq!(anthropic::unmarked(plain), json!([{"type": "text", "text": "hello"}]), "text alone, as before");
}

#[test]
fn ollamas_own_format_sends_pictures_beside_the_text() {
    let m = last(&sent(AiApi::Ollama, &with_picture()));
    assert_eq!((&m["content"], &m["images"]), (&json!("What does it show?"), &json!([PNG])), "{m}");
    assert!(last(&sent(AiApi::Ollama, &chat())).get("images").is_none(), "none, as before");
}

/// A PNG `w` × `h` pixels, its left half clear and its right half dark blue.
fn png(w: u32, h: u32) -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(w, h, |x, _| if x < w / 2 { image::Rgba([0, 0, 0, 0]) } else { image::Rgba([0, 0, 120, 255]) });
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// The pictures in the last message OpenAI's format was sent, as bytes, and its text.
fn sent_pictures(chat: &AiChat) -> (Vec<Vec<u8>>, String) {
    let m = last(&sent(AiApi::OpenAi, chat));
    let parts = m["content"].as_array().cloned().unwrap_or_default();
    // With no pictures, the content is the text alone.
    let text = m["content"].as_str().or_else(|| parts.first().and_then(|p| p["text"].as_str())).unwrap_or_default().to_string();
    let urls = parts.iter().filter_map(|p| p["image_url"]["url"].as_str().map(str::to_string));
    let pictures = urls.map(|u| mailcraft_mime::decode_base64(u.split_once(',').unwrap().1).unwrap()).collect();
    (pictures, text)
}

fn asking(images: Vec<AiImage>) -> AiChat {
    let mut turn = AiTurn::user("What do they show?");
    turn.images = images;
    AiChat { turns: vec![turn], ..chat() }
}

/// A picture wider than models look at is drawn 1568 pixels wide, as a JPEG, upright and on
/// white where it was clear; one small enough goes as it is.
#[test]
fn a_big_picture_is_drawn_smaller_and_a_small_one_goes_as_it_is() {
    let small = png(40, 20);
    assert_eq!(fit_picture(&small), Fitted::AsIs);
    let (pictures, _) = sent_pictures(&asking(vec![AiImage::new("image/png", &png(3000, 1000)), AiImage::new("image/png", &small)]));
    assert_eq!(pictures.len(), 2);
    let drawn = image::load_from_memory_with_format(&pictures[0], image::ImageFormat::Jpeg).unwrap().to_rgb8();
    assert_eq!(drawn.dimensions(), (1568, 523));
    assert!(drawn.get_pixel(100, 200).0.iter().all(|&c| c > 240), "clear is white: {:?}", drawn.get_pixel(100, 200));
    assert!(drawn.get_pixel(1400, 200).0[2] > 90, "the blue stays: {:?}", drawn.get_pixel(1400, 200));
    assert_eq!(pictures[1], small, "as it is");
}

/// What can't be read: too big to read, or not a picture; one that isn't sent as it is only
/// while it's small.
#[test]
fn a_picture_that_cant_be_read_is_never_drawn() {
    assert_eq!(fit_picture(&vec![0u8; PICTURE_FILE_MOST + 1]), Fitted::Unread);
    assert_eq!(fit_picture(b"not a picture"), Fitted::Unread);
    let mut cut = png(3000, 1000);
    cut.truncate(cut.len() / 2);
    assert_eq!(fit_picture(&cut), Fitted::Unread, "cut short");
    let server = ModelServer::start();
    let big = vec![7u8; 6 << 20];
    let e = ask(&endpoint(&server, AiApi::Anthropic), None, &asking(vec![AiImage::new("image/png", &big)])).unwrap_err();
    assert!(e.to_string().contains("a picture couldn't be read to send"), "{e}");
    assert!(server.seen().is_empty(), "nothing sent");
}

/// A question carries at most 20 pictures, a PDF's pages each counted: what's left out is said.
#[test]
fn a_question_carries_at_most_twenty_pictures() {
    let small = png(8, 8);
    let many: Vec<AiImage> = (0..PICTURES_MOST + 3).map(|_| AiImage::new("image/png", &small)).collect();
    let (pictures, text) = sent_pictures(&asking(many));
    assert_eq!(pictures.len(), PICTURES_MOST);
    assert!(text.contains("(3 pictures were left out: a question carries at most 20 pictures"), "{text}");
    let mut images = vec![AiImage::new("image/png", &small); 15];
    images.push(AiImage::pdf(&mailcraft_mime::pdf_fixtures::scan(9), AiPages::new(1, 9).unwrap()));
    images.push(AiImage::new("image/png", &small));
    let (pictures, text) = sent_pictures(&asking(images));
    assert_eq!(pictures.len(), PICTURES_MOST, "15 pictures and the PDF's first 5 pages");
    assert!(text.contains("(Only the PDF's first 5 pages of 9 are shown.)") && text.contains("(1 picture was left out"), "{text}");
}

/// A PDF's pages are those its picture names: a page it hasn't is said so, with nothing drawn.
#[test]
fn a_pdfs_pages_are_those_asked_for() {
    let scan = mailcraft_mime::pdf_fixtures::scan(8);
    let (pictures, text) = sent_pictures(&asking(vec![AiImage::pdf(&scan, AiPages::new(3, 7).unwrap())]));
    assert_eq!(pictures.len(), 5);
    assert!(text.ends_with("(Pages 3 to 7 of the PDF's 8 are shown.)"), "{text}");
    let (pictures, text) = sent_pictures(&asking(vec![AiImage::pdf(&scan, AiPages::new(6, 40).unwrap())]));
    assert_eq!(pictures.len(), 3);
    assert!(text.ends_with("(Pages 6 to 8 of the PDF's 8 are shown.)"), "{text}");
    let (pictures, text) = sent_pictures(&asking(vec![AiImage::pdf(&scan, AiPages::new(9, 12).unwrap())]));
    assert!(pictures.is_empty());
    assert!(text.ends_with("(The PDF has 8 pages: there's no page 9.)"), "{text}");
    let (pictures, text) = sent_pictures(&asking(vec![AiImage::pdf(&scan, AiPages::new(1, 8).unwrap())]));
    assert_eq!(pictures.len(), 8);
    assert!(text.ends_with("What do they show?"), "all of it, nothing to say: {text}");
    assert_eq!(pdf_pages_from(&scan, 8, 2).map(|(p, n)| (p.len(), n)), Some((0, 8)), "past its last page");
}

/// The fuzz target's seeds fit as they should; cut short or with a byte changed throughout (the
/// fuzz target goes further), a picture is fitted or not, never a crash.
#[test]
fn the_seeds_fit_and_damage_never_panics() {
    let seed = |name: &str| std::fs::read(format!("{}/../../fuzz/seeds/picture_fit/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let wide = seed("wide.png");
    assert!(matches!(fit_picture(&wide), Fitted::Smaller(_)), "wider than a model looks at");
    assert_eq!((fit_picture(&seed("small.png")), fit_picture(&seed("tiny.gif"))), (Fitted::AsIs, Fitted::AsIs));
    for at in (0..wide.len()).step_by(7) {
        let _ = fit_picture(&wide[..at]);
        let mut changed = wide.clone();
        changed[at] ^= 0x5a;
        let _ = fit_picture(&changed);
    }
}
