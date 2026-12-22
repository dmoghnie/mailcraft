//! What the web gives MailCraft's AI: a search provider's answer (Brave Search's or Tavily's,
//! by the input's first byte), or a page fetched, its `Content-Type` up to the first NUL and its
//! body after. Whatever they say, they're read without a panic and within their caps.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_model::WebProvider;
use mailcraft_model::job::{WEB_HIT_CHARS, WEB_HITS_MOST, WEB_LINKS_MOST, WEB_PAGE_CHARS};
use mailcraft_net::http::web::{hits, page_of};

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else { return };
    match first % 3 {
        0 | 1 => {
            let provider = if first % 3 == 0 { WebProvider::Brave } else { WebProvider::Tavily };
            if let Ok(found) = hits(provider, rest) {
                assert!(found.len() <= WEB_HITS_MOST);
                assert!(found.iter().all(|h| h.title.chars().count() <= WEB_HIT_CHARS && h.snippet.chars().count() <= WEB_HIT_CHARS));
            }
        }
        _ => {
            let (kind, body) = match rest.iter().position(|b| *b == 0) {
                Some(at) => (rest.get(..at).unwrap_or_default(), rest.get(at + 1..).unwrap_or_default()),
                None => (&[][..], rest),
            };
            let kind = std::str::from_utf8(kind).ok();
            if let Ok(page) = page_of("https://example.org/", kind, body) {
                assert!(page.text.chars().count() <= WEB_PAGE_CHARS);
                assert!(page.links.len() <= WEB_LINKS_MOST);
            }
        }
    }
});
