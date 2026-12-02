//! A scanned PDF's pages drawn for a model that sees pictures (`mailcraft_net::ai::pdf_pages`):
//! whatever the file holds, drawing ends without a crash, with no more pages than asked, each a
//! JPEG.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some((pages, count)) = mailcraft_net::ai::pdf_pages(data, 2) {
        assert!(!pages.is_empty() && pages.len() <= 2 && pages.len() <= count);
        assert!(pages.iter().all(|p| p.starts_with(&[0xff, 0xd8])), "JPEGs");
    }
});
