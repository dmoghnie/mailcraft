//! The web for MailCraft's AI (owner decision 11): a search through Brave Search or Tavily, with
//! the key kept for it, and a page fetched by its link. Pages come from the public internet
//! alone: every hop, each redirect included, is checked against the domains the person blocked
//! and connected through [`crate::stream::tcp_public`], over HTTPS only (an `http` link is tried
//! as `https`). What comes back is hostile: the providers' JSON is read with caps, a page is
//! read up to [`WEB_PAGE_BYTES`] and its text kept up to [`WEB_PAGE_CHARS`]. A key never shows
//! in an error.

use std::io::{Read, Write};

use mailcraft_model::job::{WEB_HIT_CHARS, WEB_HITS_MOST, WEB_LINK_CHARS, WEB_LINKS_MOST, WEB_PAGE_BYTES, WEB_PAGE_CHARS, WEB_QUERY_CHARS};
use mailcraft_model::{ScriptHttp, WebFetch, WebHit, WebPage, WebPageKind, WebProvider, WebSearch};
use serde_json::{Value, json};

use super::{MAX_REDIRECTS, Request, Response, Url, exchange, pct, redirect};
use crate::{NetError, Result};

#[cfg(test)]
mod tests;

/// The largest answer a search provider may give, in bytes.
pub const SEARCH_ANSWER_MOST: usize = 2 << 20;
/// The longest link fetched, in characters.
const URL_CHARS: usize = 8192;
/// What a page is asked for as.
const ACCEPT: &str = "text/html, application/xhtml+xml, text/plain;q=0.9, application/pdf;q=0.8, */*;q=0.1";
/// Kinds of page read as plain text, besides `text/*`.
const TEXTUAL: [&str; 6] =
    ["application/json", "application/xml", "application/rss+xml", "application/atom+xml", "application/ld+json", "application/javascript"];

/// What went wrong, as the engine (and so the model) is told it: never with a key.
type Said<T> = std::result::Result<T, String>;

/// `search` through its provider with `key`, on a connection to the internet alone that `stop`
/// can shut.
pub(crate) fn search(search: &WebSearch, key: &str, stop: &crate::stream::stop::Stop) -> Said<Vec<WebHit>> {
    search_with(search, key, |url| {
        let sock = crate::stream::tcp_public(&url.host, url.port)?;
        stop.watch_socket(&sock)?;
        stop.secured(crate::stream::tls(sock, &url.host)?, crate::stream::IO_TIMEOUT)
    })
}

/// The page `fetch` names, each hop on a connection to the internet alone that `stop` can shut.
pub(crate) fn fetch(fetch: &WebFetch, stop: &crate::stream::stop::Stop) -> Said<WebPage> {
    fetch_with(fetch, |url| {
        let sock = crate::stream::tcp_public(&url.host, url.port)?;
        stop.watch_socket(&sock)?;
        stop.secured(crate::stream::tls(sock, &url.host)?, crate::stream::IO_TIMEOUT)
    })
}

/// `said` with `key` taken out, should anything have put it there (a server that echoes it).
fn scrubbed(said: &str, key: &str) -> String {
    let key = key.trim();
    if key.len() < 4 { said.to_string() } else { said.replace(key, "[key]") }
}

/// The request `search` goes as, with `key`: Brave's a GET with its token in a header, Tavily's
/// a POST of JSON with the key as a bearer token.
pub fn search_request(search: &WebSearch, key: &str) -> Request {
    let query: String = search.query.trim().chars().take(WEB_QUERY_CHARS).collect();
    let count = usize::from(search.count).clamp(1, WEB_HITS_MOST);
    let key = key.trim();
    match search.provider {
        WebProvider::Brave => {
            let url = format!("https://{}/res/v1/web/search?q={}&count={count}", WebProvider::Brave.host(), pct(&query));
            Request::get(&url, SEARCH_ANSWER_MOST).header("Accept", "application/json").header("X-Subscription-Token", key)
        }
        WebProvider::Tavily => {
            let url = format!("https://{}/search", WebProvider::Tavily.host());
            let body = json!({"query": query, "max_results": count}).to_string().into_bytes();
            Request::post(&url, "application/json", body, SEARCH_ANSWER_MOST)
                .header("Accept", "application/json")
                .header("Authorization", &format!("Bearer {key}"))
        }
    }
}

/// [`search`], connecting through `open` (a test's local server). Never follows a redirect:
/// the key goes to the provider alone.
fn search_with<S: Read + Write>(search: &WebSearch, key: &str, open: impl FnOnce(&Url) -> Result<S>) -> Said<Vec<WebHit>> {
    searched(search, key, open).map_err(|e| scrubbed(&e, key))
}

fn searched<S: Read + Write>(search: &WebSearch, key: &str, open: impl FnOnce(&Url) -> Result<S>) -> Said<Vec<WebHit>> {
    let label = search.provider.label();
    if search.query.trim().is_empty() {
        return Err("there's nothing to search for".into());
    }
    if key.trim().is_empty() || key.len() > 4096 || key.bytes().any(|b| b.is_ascii_control()) {
        return Err(format!("the key kept for {label} can't be sent: add it again in AI settings"));
    }
    let req = search_request(search, key);
    let url = Url::parse(&req.url).map_err(|_| format!("the search couldn't be sent to {label}"))?;
    let mut stream = open(&url).map_err(|e| format!("couldn't reach {label}: {e}"))?;
    let resp = exchange(&mut stream, &req, &url).map_err(|e| match e {
        NetError::Protocol(m) if m.starts_with("the response is larger than ") => format!("{label}'s answer is too large"),
        _ => format!("couldn't read {label}'s answer"),
    })?;
    match resp.status {
        200..=299 => hits(search.provider, &resp.body),
        401 | 403 => Err(format!("{label} refused the key kept for it: check it in AI settings")),
        429 => Err(format!("{label}'s limit was reached: try again later")),
        status => Err(format!("{label} answered HTTP {status}")),
    }
}

/// The results in `body`, the answer of `provider`'s search: at most [`WEB_HITS_MOST`], each
/// with a web link, its title and text as plain text of at most [`WEB_HIT_CHARS`] characters.
/// Brave's are under `web.results` (none when it found nothing), with `description`; Tavily's
/// under `results`, with `content`.
pub fn hits(provider: WebProvider, body: &[u8]) -> Said<Vec<WebHit>> {
    let label = provider.label();
    let answer: Value = serde_json::from_slice(body).map_err(|_| format!("{label} answered something other than JSON"))?;
    let (list, text) = match provider {
        WebProvider::Brave => (answer.pointer("/web/results"), "description"),
        WebProvider::Tavily => (answer.get("results"), "content"),
    };
    let Some(list) = list else { return Ok(Vec::new()) };
    let list = list.as_array().ok_or_else(|| format!("{label}'s answer has no list of results"))?;
    let field = |item: &Value, key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let mut out: Vec<WebHit> = Vec::new();
    for item in list {
        if out.len() >= WEB_HITS_MOST {
            break;
        }
        let url = field(item, "url").trim().to_string();
        if url.chars().count() > WEB_LINK_CHARS || Url::parse(&url).is_err() || out.iter().any(|h| h.url == url) {
            continue;
        }
        out.push(WebHit { title: plain(&field(item, "title"), WEB_HIT_CHARS), url, snippet: plain(&field(item, text), WEB_HIT_CHARS) });
    }
    Ok(out)
}

/// `s` as plain text: tags left out (Brave marks the words found with `<strong>`), the common
/// entities read, controls and runs of spaces made one space, at most `most` characters.
fn plain(s: &str, most: usize) -> String {
    let mut text = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => text.push(c),
            _ => {}
        }
        if text.len() > most.saturating_mul(8) {
            break;
        }
    }
    let entities = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&#x27;", "'"), ("&nbsp;", " "), ("&amp;", "&")];
    let text = entities.iter().fold(text, |t, (entity, c)| t.replace(entity, c));
    text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// `url` over HTTPS: an `http` link is tried as `https` (on 443 where it named no port).
fn secure(url: Url) -> Url {
    if url.https {
        return url;
    }
    let port = if url.port == 80 { 443 } else { url.port };
    Url { https: true, port, ..url }
}

/// `url` written out whole.
fn link(url: &Url) -> String {
    format!("{}{}", url.origin(), url.path)
}

/// [`fetch`], connecting each hop through `open` (a test's local server).
fn fetch_with<S: Read + Write>(fetch: &WebFetch, mut open: impl FnMut(&Url) -> Result<S>) -> Said<WebPage> {
    if fetch.url.chars().count() > URL_CHARS {
        return Err("the link is too long".into());
    }
    let mut url = secure(Url::parse(&fetch.url).map_err(|_| "that isn't a web address MailCraft can fetch".to_string())?);
    for _ in 0..=MAX_REDIRECTS {
        if ScriptHttp::host_blocked(&url.host, &fetch.blocked) {
            return Err(format!("{} is blocked in AI settings", url.host));
        }
        let req = Request::get(&link(&url), WEB_PAGE_BYTES).header("Accept", ACCEPT);
        let mut stream = open(&url).map_err(|e| format!("couldn't reach {}: {e}", url.host))?;
        let resp = exchange(&mut stream, &req, &url).map_err(|e| match e {
            NetError::Protocol(m) if m.starts_with("the response is larger than ") => format!("the page is larger than {} MB", WEB_PAGE_BYTES >> 20),
            _ => format!("couldn't read the page from {}", url.host),
        })?;
        if let Some(location) = redirect(&resp) {
            url = secure(url.join(location).map_err(|_| "the page redirected to an address MailCraft can't fetch".to_string())?);
            continue;
        }
        return page(&url, &resp);
    }
    Err(format!("the page redirected more than {MAX_REDIRECTS} times"))
}

/// The page `resp` holds, read from `url`.
fn page(url: &Url, resp: &Response) -> Said<WebPage> {
    if !resp.ok() {
        return Err(format!("{} answered HTTP {}", url.host, resp.status));
    }
    if resp.header("Content-Encoding").is_some_and(|e| !e.trim().is_empty() && !e.trim().eq_ignore_ascii_case("identity")) {
        return Err("the page came compressed, which MailCraft doesn't read".into());
    }
    page_of(&link(url), resp.header("Content-Type"), &resp.body)
}

/// A page whose link is `url`, as `body` reads by its `Content-Type` (by its first bytes when it
/// gives none): HTML as text with its links, plain text as it is, a PDF's text.
pub fn page_of(url: &str, content_type: Option<&str>, body: &[u8]) -> Said<WebPage> {
    let (media, charset) = media(content_type.unwrap_or_default());
    let kind = match media.as_str() {
        "text/html" | "application/xhtml+xml" => WebPageKind::Html,
        "application/pdf" => WebPageKind::Pdf,
        m if m.starts_with("text/") || TEXTUAL.contains(&m) => WebPageKind::Text,
        "" | "application/octet-stream" => sniffed(body)?,
        other => return Err(format!("the page is {other}, which MailCraft doesn't read as text")),
    };
    let (text, links) = match kind {
        WebPageKind::Pdf => (mailcraft_mime::pdf_text(body).ok_or("the PDF has no text MailCraft can read: it may be a scan")?, Vec::new()),
        WebPageKind::Html => {
            let html = decoded(body, &charset);
            let links = mailcraft_mime::html_links(&html).into_iter().filter(|l| l.chars().count() <= WEB_LINK_CHARS).take(WEB_LINKS_MOST).collect();
            (mailcraft_mime::html_to_text(&html), links)
        }
        WebPageKind::Text => (decoded(body, &charset), Vec::new()),
    };
    let cut = text.chars().nth(WEB_PAGE_CHARS).is_some();
    let text = if cut { text.chars().take(WEB_PAGE_CHARS).collect() } else { text };
    let bytes = u64::try_from(body.len()).unwrap_or(u64::MAX);
    Ok(WebPage { url: url.to_string(), kind, text, links, bytes, cut })
}

/// A `Content-Type`'s media type, lower case (at most 60 characters a server may say, and only
/// those a type is written in), and its `charset`.
fn media(content_type: &str) -> (String, String) {
    let mut parts = content_type.split(';');
    let media: String = parts.next().unwrap_or_default().trim().to_ascii_lowercase().chars().take(60).collect();
    let media = if media.chars().all(|c| c.is_ascii_alphanumeric() || "/.+-_".contains(c)) { media } else { "unknown".into() };
    let charset = parts
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, v)| v.trim().trim_matches('"').to_string());
    (media, charset.unwrap_or_default())
}

/// What a page that says nothing of its kind is, by its first bytes.
fn sniffed(body: &[u8]) -> Said<WebPageKind> {
    if body.starts_with(b"%PDF-") {
        return Ok(WebPageKind::Pdf);
    }
    let start = String::from_utf8_lossy(body.get(..1024).unwrap_or(body)).to_ascii_lowercase();
    if start.contains("<html") || start.contains("<!doctype html") {
        return Ok(WebPageKind::Html);
    }
    if std::str::from_utf8(body).is_ok() {
        return Ok(WebPageKind::Text);
    }
    Err("the page isn't text MailCraft can read".into())
}

/// `body` as text, in the character set it names (UTF-8 when none, or one not known).
fn decoded(body: &[u8], charset: &str) -> String {
    let utf8 = charset.is_empty() || charset.eq_ignore_ascii_case("utf-8") || charset.eq_ignore_ascii_case("utf8");
    match utf8 {
        true => String::from_utf8_lossy(body).into_owned(),
        false => mailcraft_mime::decode_in(charset, body).unwrap_or_else(|| String::from_utf8_lossy(body).into_owned()),
    }
}
