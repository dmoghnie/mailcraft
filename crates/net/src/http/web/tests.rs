//! The web for MailCraft's AI against local fixtures, never a real provider or site: the
//! providers' requests and hostile answers, a key never in an error, and pages fetched over
//! HTTPS alone, each redirect checked again.

use std::net::TcpStream;

use super::*;
use crate::http::tests::serve;

const KEY: &str = "bsk-test-0123456789";

fn search(provider: WebProvider, query: &str) -> WebSearch {
    WebSearch { provider, query: query.into(), count: 5 }
}

fn ok_json(body: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

fn local(base: &str) -> impl Fn(&Url) -> Result<TcpStream> + '_ {
    move |_| Ok(TcpStream::connect(base.trim_start_matches("http://"))?)
}

#[test]
fn brave_is_asked_with_its_token_and_its_results_read_as_plain_text() {
    let answer = r#"{"web":{"results":[
        {"title":"Storyboard <strong>tips</strong>","url":"https://example.org/a","description":"How &amp; why <strong>boards</strong>\n work"},
        {"title":"No link","description":"dropped"},
        {"title":"Bad link","url":"javascript:alert(1)","description":"dropped"},
        {"title":"Again","url":"https://example.org/a","description":"the same link once"}]}}"#;
    let (base, server) = serve(vec![ok_json(answer)]);
    let hits = search_with(&search(WebProvider::Brave, "storyboard tips & tricks"), KEY, |url| {
        assert_eq!((url.host.as_str(), url.https), ("api.search.brave.com", true));
        local(&base)(url)
    })
    .unwrap();
    assert_eq!(hits, [WebHit { title: "Storyboard tips".into(), url: "https://example.org/a".into(), snippet: "How & why boards work".into() }]);
    let seen = server.join().unwrap();
    let request = seen.first().unwrap();
    assert!(request.starts_with("GET /res/v1/web/search?q=storyboard%20tips%20%26%20tricks&count=5 HTTP/1.1"), "{request}");
    assert!(request.contains(&format!("X-Subscription-Token: {KEY}")), "{request}");
}

#[test]
fn tavily_is_posted_json_with_a_bearer_key() {
    let answer = r#"{"results":[{"title":"T","url":"https://example.net/t","content":"text"}]}"#;
    let (base, server) = serve(vec![ok_json(answer)]);
    let hits = search_with(&search(WebProvider::Tavily, "agenda"), KEY, local(&base)).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].snippet, "text");
    let seen = server.join().unwrap();
    let request = seen.first().unwrap();
    assert!(request.starts_with("POST /search HTTP/1.1"), "{request}");
    assert!(request.contains(&format!("Authorization: Bearer {KEY}")), "{request}");
    assert!(request.contains(r#"{"max_results":5,"query":"agenda"}"#) || request.contains(r#"{"query":"agenda","max_results":5}"#), "{request}");
}

/// Whatever a provider answers, and however, its key isn't in what the model is told.
#[test]
fn a_key_never_shows_in_an_error() {
    let echoed = format!("HTTP/1.1 401 {KEY}\r\nContent-Length: {}\r\n\r\n{KEY}", KEY.len()).into_bytes();
    let teapot = format!("HTTP/1.1 418 {KEY}\r\nContent-Length: 0\r\n\r\n").into_bytes();
    let not_json = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\nbad {KEY}", KEY.len() + 4).into_bytes();
    let too_big = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", SEARCH_ANSWER_MOST + 1).into_bytes();
    let limited = b"HTTP/1.1 429 Too Many\r\nContent-Length: 0\r\n\r\n".to_vec();
    let (base, server) = serve(vec![echoed, teapot, not_json, too_big, limited]);
    let mut errors = Vec::new();
    for _ in 0..5 {
        errors.push(search_with(&search(WebProvider::Brave, "q"), KEY, local(&base)).unwrap_err());
    }
    // A connection that fails says so, keyless too.
    errors.push(search_with(&search(WebProvider::Tavily, "q"), KEY, |_| Err::<TcpStream, _>(NetError::Protocol(format!("echo {KEY}")))).unwrap_err());
    for e in &errors {
        assert!(!e.contains(KEY) && !e.contains("0123456789"), "{e}");
    }
    assert!(errors[0].contains("refused the key"), "{errors:?}");
    assert!(errors[1].contains("HTTP 418"), "{errors:?}");
    assert!(errors[4].contains("limit"), "{errors:?}");
    assert_eq!(server.join().unwrap().len(), 5);
    // A key with a line break, or none, isn't sent.
    for bad in ["", "  ", "a\r\nX-Other: 1"] {
        assert!(search_with(&search(WebProvider::Brave, "q"), bad, |_| -> Result<TcpStream> { panic!("not sent") }).is_err());
    }
}

/// Hostile answers: wrong shapes, too many results, results too long, nested deep.
#[test]
fn a_providers_answer_is_read_within_its_caps() {
    assert_eq!(hits(WebProvider::Brave, br#"{"query":{}}"#), Ok(Vec::new()), "nothing found");
    assert!(hits(WebProvider::Brave, br#"{"web":{"results":"no"}}"#).is_err());
    assert!(hits(WebProvider::Tavily, b"\xff\xfe").is_err());
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(hits(WebProvider::Tavily, deep.as_bytes()).is_err());
    let long = "w ".repeat(50_000);
    let many: Vec<Value> = (0..200).map(|n| json!({"title": long, "url": format!("https://example.org/{n}"), "content": long})).collect();
    let found = hits(WebProvider::Tavily, json!({"results": many}).to_string().as_bytes()).unwrap();
    assert_eq!(found.len(), WEB_HITS_MOST);
    assert!(found.iter().all(|h| h.title.chars().count() <= WEB_HIT_CHARS && h.snippet.chars().count() <= WEB_HIT_CHARS));
    let odd = json!({"results": [{"title": 4, "url": ["x"], "content": null}, {"url": "https://example.org/ok", "title": {"a": 1}}]});
    assert_eq!(hits(WebProvider::Tavily, odd.to_string().as_bytes()).unwrap().len(), 1);
}

fn html(body: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

fn moved(to: &str) -> Vec<u8> {
    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n").into_bytes()
}

fn fetching(url: &str, blocked: &[&str]) -> WebFetch {
    WebFetch { url: url.into(), blocked: blocked.iter().map(|b| (*b).to_string()).collect() }
}

#[test]
fn a_page_is_read_as_text_with_its_links_over_https_alone() {
    let page = r#"<html><body><h1>Agenda</h1><p>Read <a href="https://example.org/next">the next</a>.</p></body></html>"#;
    let (base, server) = serve(vec![moved("http://www.example.org/b"), html(page)]);
    let mut opened = Vec::new();
    let got = fetch_with(&fetching("http://example.org/a", &[]), |url| {
        opened.push((url.https, url.host.clone(), url.port));
        local(&base)(url)
    })
    .unwrap();
    // The link and the redirect to plain http were both tried as https.
    assert_eq!(opened, [(true, "example.org".to_string(), 443), (true, "www.example.org".to_string(), 443)]);
    assert_eq!(got.url, "https://www.example.org/b");
    assert_eq!(got.kind, WebPageKind::Html);
    assert!(got.text.contains("Agenda") && got.text.contains("the next"), "{}", got.text);
    assert_eq!(got.links, ["https://example.org/next"]);
    assert_eq!(server.join().unwrap().len(), 2);
}

/// Every hop is checked: a redirect to a blocked domain (or one of its subdomains) goes no
/// further, nor do more than five redirects.
#[test]
fn each_redirect_is_checked_again() {
    let (base, server) = serve(vec![moved("https://deep.blocked.example/x")]);
    let mut hosts = Vec::new();
    let refused = fetch_with(&fetching("https://example.org/", &["blocked.example"]), |url| {
        hosts.push(url.host.clone());
        local(&base)(url)
    });
    assert_eq!(refused, Err("deep.blocked.example is blocked in AI settings".into()));
    assert_eq!(hosts, ["example.org"], "the blocked host was never connected to");
    assert_eq!(server.join().unwrap().len(), 1);

    let hops: Vec<Vec<u8>> = (0..=MAX_REDIRECTS).map(|n| moved(&format!("/hop{n}"))).collect();
    let (base, server) = serve(hops);
    let looped = fetch_with(&fetching("https://example.org/", &[]), local(&base));
    assert!(looped.is_err_and(|e| e.contains("more than 5")));
    assert_eq!(server.join().unwrap().len(), MAX_REDIRECTS + 1);

    // Blocked at the start: nothing is opened.
    let start = fetch_with(&fetching("https://Blocked.Example./", &["blocked.example"]), |_| -> Result<TcpStream> { panic!("not opened") });
    assert!(start.is_err());
}

/// The real transport: a page on this computer, or its network, is refused before any
/// request, whatever its link says.
#[test]
fn a_page_off_the_public_internet_is_refused() {
    let stop = crate::stream::stop::Stop::default();
    for url in ["https://127.0.0.1/", "http://localhost:8080/", "https://[::1]/", "https://10.0.0.1/", "https://169.254.169.254/latest"] {
        let refused = fetch(&fetching(url, &[]), &stop);
        assert!(refused.as_ref().is_err_and(|e| e.contains("only addresses on the internet")), "{url}: {refused:?}");
    }
    for url in ["ftp://example.org/", "file:///etc/passwd", "https://user@example.org/", "not a link"] {
        assert!(fetch(&fetching(url, &[]), &stop).is_err(), "{url}");
    }
}

#[test]
fn a_page_is_capped_and_read_by_its_kind() {
    let too_big = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", WEB_PAGE_BYTES + 1).into_bytes();
    let gzipped = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Encoding: gzip\r\nContent-Length: 2\r\n\r\n\x1f\x8b".to_vec();
    let missing = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec();
    let (base, server) = serve(vec![too_big, gzipped, missing]);
    let mut said = Vec::new();
    for _ in 0..3 {
        said.push(fetch_with(&fetching("https://example.org/", &[]), local(&base)).unwrap_err());
    }
    assert!(said[0].contains("larger than 5 MB"), "{said:?}");
    assert!(said[1].contains("compressed"), "{said:?}");
    assert!(said[2].contains("HTTP 404"), "{said:?}");
    assert_eq!(server.join().unwrap().len(), 3);

    let text = page_of("https://example.org/t", Some("text/plain; charset=iso-8859-1"), b"caf\xe9").unwrap();
    assert_eq!((text.kind, text.text.as_str(), text.bytes), (WebPageKind::Text, "café", 4));
    let long = "x".repeat(WEB_PAGE_CHARS + 10);
    let cut = page_of("https://example.org/l", Some("text/plain"), long.as_bytes()).unwrap();
    assert!(cut.cut && cut.text.chars().count() == WEB_PAGE_CHARS);
    assert!(page_of("https://example.org/p", Some("image/png"), b"\x89PNG").is_err_and(|e| e.contains("image/png")));
    assert!(page_of("https://example.org/p", Some("evil\r\nheader"), b"x").is_err_and(|e| !e.contains('\r')));
    let scan = mailcraft_mime::pdf_fixtures::scan(1);
    assert!(page_of("https://example.org/s.pdf", Some("application/pdf"), &scan).is_err_and(|e| e.contains("scan")));
    // Said nothing of its kind: by its first bytes.
    assert!(page_of("https://example.org/s", None, &scan).is_err_and(|e| e.contains("scan")));
    assert_eq!(page_of("https://example.org/h", None, b"<!DOCTYPE html><p>hi</p>").unwrap().kind, WebPageKind::Html);
    assert!(page_of("https://example.org/b", None, b"\xff\xfe\x00binary").is_err());
}
