//! What looks like a credential, in what the person says to MailCraft's AI and in a kept
//! script's code (issue #225): a private key's block, a JSON Web Token, a field named for a
//! key or a password given a value (`"api_key": "…"`, `API_KEY=…`), and a token made like
//! one (a known key's prefix, or a long run of letters and digits with nothing of a word, a
//! hash or an address about it). False alarms are kept few: what's in a link, an address or a
//! message id, a hexadecimal hash or one labelled as a hash, a path, words run together, and
//! placeholders (`<your key>`, `xxxx`) are not taken for one.

use std::ops::Range;

/// Which kind of credential was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    PrivateKey,
    Jwt,
    Field,
    Token,
}

impl Kind {
    /// The kind, for the person (and the model's refusals).
    pub fn said(self) -> &'static str {
        match self {
            Kind::PrivateKey => "a private key",
            Kind::Jwt => "a sign-in token (JWT)",
            Kind::Field => "a key or password field",
            Kind::Token => "an API key or token",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Kind::PrivateKey => "privateKey",
            Kind::Jwt => "jwt",
            Kind::Field => "field",
            Kind::Token => "token",
        }
    }
}

/// A credential found: its kind, what of the text is to be replaced (a field's value with its
/// quotes), and the value itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub span: Range<usize>,
    pub value: Range<usize>,
}

/// The shortest token taken for a key without a known prefix, and with one.
const TOKEN_LEAST: usize = 24;
const PREFIXED_LEAST: usize = 20;
/// The longest token looked at: longer, it's data (a picture's base64), not a key.
const TOKEN_MOST: usize = 512;
/// The shortest value a key or password field is taken with when quoted, and when not.
const QUOTED_LEAST: usize = 8;
const BARE_LEAST: usize = 16;
/// The bits of entropy per character a token has at least.
const ENTROPY_LEAST: f64 = 3.5;

/// Prefixes keys are made with by the services that issue them.
const PREFIXES: [&str; 20] = [
    "sk-",
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "pk_live_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xapp-",
    "AKIA",
    "AIza",
    "SG.",
    "hf_",
    "npm_",
];

/// Field names a key or password is given under, without `_`, `-` and spaces, in lower case.
const FIELDS: [&str; 18] = [
    "apikey",
    "xapikey",
    "apisecret",
    "accesstoken",
    "authtoken",
    "bearertoken",
    "refreshtoken",
    "sessiontoken",
    "token",
    "secret",
    "clientsecret",
    "secretkey",
    "secretaccesskey",
    "accesskey",
    "privatekey",
    "password",
    "passwd",
    "passphrase",
];

/// Words before a token on its line that say it's a hash, a fingerprint or an id, not a key.
const NOT_A_KEY: [&str; 14] =
    ["sha", "md5", "hash", "digest", "checksum", "fingerprint", "bh=", "dkim", "integrity", "etag", "message-id", "boundary", "data:", "base64,"];

/// The characters a token is made of.
fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=' | '.')
}

/// Every credential `text` holds, in order, none overlapping another.
pub fn all(text: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    found.extend(private_keys(text));
    found.extend(jwts(text));
    found.extend(fields(text, true));
    found.extend(tokens(text));
    found.sort_by_key(|f| (f.span.start, std::cmp::Reverse(f.span.end)));
    let mut kept: Vec<Found> = Vec::new();
    for f in found {
        if kept.last().is_none_or(|k| f.span.start >= k.span.end) {
            kept.push(f);
        }
    }
    kept
}

/// The first credential `text` holds.
pub fn first(text: &str) -> Option<Found> {
    all(text).into_iter().next()
}

/// The credentials a script's code `code` holds: in its strings' literals (a token, a JWT, a
/// private key), or as a key or password field given a literal (`api_key: "…"`). A field
/// given a value worked out (`secret("name")`, `params.key`) isn't one.
pub fn in_code(code: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for lit in literals(code) {
        let Some(inner) = code.get(lit.inner.clone()) else { continue };
        for mut f in private_keys(inner).into_iter().chain(jwts(inner)).chain(tokens(inner)) {
            f.span = (f.span.start + lit.inner.start)..(f.span.end + lit.inner.start);
            f.value = f.span.clone();
            found.push(f);
        }
    }
    found.extend(fields(code, false));
    found.sort_by_key(|f| (f.span.start, std::cmp::Reverse(f.span.end)));
    let mut kept: Vec<Found> = Vec::new();
    for f in found {
        if kept.last().is_none_or(|k| f.span.start >= k.span.end) {
            kept.push(f);
        }
    }
    kept
}

/// The private keys' blocks: from `-----BEGIN … PRIVATE KEY-----` to its end line, or to the
/// text's end.
fn private_keys(text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text.get(from..).and_then(|r| r.find("-----BEGIN ")) {
        let start = from + at;
        let head_end = text.get(start + 11..).and_then(|r| r.find("-----")).map(|e| start + 11 + e);
        let Some(head_end) = head_end else { break };
        let label = text.get(start + 11..head_end).unwrap_or_default();
        from = head_end + 5;
        if !label.contains("PRIVATE KEY") || label.len() > 40 {
            continue;
        }
        let end = text
            .get(from..)
            .and_then(|r| r.find("-----END "))
            .and_then(|e| {
                let close = from + e + 9;
                text.get(close..).and_then(|r| r.find("-----")).map(|c| close + c + 5)
            })
            .unwrap_or(text.len());
        out.push(Found { kind: Kind::PrivateKey, span: start..end, value: start..end });
        from = end;
    }
    out
}

/// The JSON Web Tokens: three base64url parts, the first two JSON objects (`eyJ`).
fn jwts(text: &str) -> Vec<Found> {
    let b64url = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text.get(from..).and_then(|r| r.find("eyJ")) {
        let start = from + at;
        from = start + 3;
        if text.get(..start).and_then(|b| b.chars().next_back()).is_some_and(b64url) {
            continue;
        }
        let rest = text.get(start..).unwrap_or_default();
        let mut parts = Vec::new();
        let mut len = 0;
        for part in rest.splitn(3, '.') {
            let n = part.find(|c: char| !b64url(c)).unwrap_or(part.len());
            parts.push(n);
            len += n;
            if n < part.len() {
                break;
            }
            len += 1;
        }
        let whole = parts.len() == 3 && parts[0] >= 10 && parts[1] >= 10 && rest.get(parts[0] + 1..).is_some_and(|r| r.starts_with("eyJ"));
        if whole {
            let end = start + len.min(rest.len());
            let end = if text.get(..end).is_some_and(|t| t.ends_with('.')) { end - 1 } else { end };
            out.push(Found { kind: Kind::Jwt, span: start..end, value: start..end });
            from = end;
        }
    }
    out
}

/// A field named for a key or a password given a value: `"api_key": "…"`, `password = '…'`,
/// `API_KEY=…` (a value not quoted only in what's said, where it's a long token's characters).
fn fields(text: &str, bare: bool) -> Vec<Found> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if !(c.is_ascii_alphabetic() || c == b'_') || (i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-')) {
            i += 1;
        }
        let name: String = text.get(start..i).unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
        if !FIELDS.contains(&name.as_str()) {
            continue;
        }
        let mut j = i;
        if bytes.get(j).is_some_and(|b| matches!(b, b'"' | b'\'')) {
            j += 1;
        }
        while bytes.get(j).is_some_and(|b| *b == b' ' || *b == b'\t') {
            j += 1;
        }
        if !bytes.get(j).is_some_and(|b| matches!(b, b':' | b'=')) {
            continue;
        }
        j += 1;
        while bytes.get(j).is_some_and(|b| *b == b' ' || *b == b'\t') {
            j += 1;
        }
        // A password may have spaces; a key never does.
        let spaced = matches!(name.as_str(), "password" | "passwd" | "passphrase");
        if let Some(f) = field_value(text, j, bare, spaced) {
            i = f.span.end;
            out.push(f);
        }
    }
    out
}

/// The value a field is given from `at`: quoted (with spaces only when `spaced`, a password's),
/// or bare (when `bare`) a long run of a token's characters.
fn field_value(text: &str, at: usize, bare: bool, spaced: bool) -> Option<Found> {
    let quote = text.as_bytes().get(at).copied().filter(|b| matches!(b, b'"' | b'\''));
    if let Some(q) = quote {
        let inner_start = at + 1;
        let close = text.get(inner_start..)?.find(|c: char| c == char::from(q) || c == '\n')?;
        let inner = inner_start..inner_start + close;
        if text.as_bytes().get(inner.end) != Some(&q) {
            return None;
        }
        let value = text.get(inner.clone())?;
        if value.chars().count() < QUOTED_LEAST || placeholder(value) || (!spaced && value.contains(char::is_whitespace)) {
            return None;
        }
        return Some(Found { kind: Kind::Field, span: at..inner.end + 1, value: inner });
    }
    if !bare {
        return None;
    }
    let rest = text.get(at..)?;
    let len = rest.find(|c: char| !token_char(c)).unwrap_or(rest.len());
    let value = rest.get(..len)?.trim_end_matches('.');
    if value.len() < BARE_LEAST || placeholder(value) || !value.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(Found { kind: Kind::Field, span: at..at + value.len(), value: at..at + value.len() })
}

/// Whether a field's value is a placeholder, not a key: `<your key>`, `${API_KEY}`, `xxxx`,
/// `****`, `your_api_key`, `example`.
fn placeholder(value: &str) -> bool {
    let v = value.trim();
    let lower = v.to_lowercase();
    let mut chars = v.chars();
    let first = chars.next();
    v.starts_with('<')
        || v.starts_with("${")
        || v.starts_with("{{")
        || first.is_some_and(|f| v.chars().all(|c| c == f))
        || ["your", "example", "placeholder", "redacted", "changeme", "secret("].iter().any(|w| lower.contains(w))
}

/// The tokens made like keys: a known prefix, or a long, unwordlike run of letters and digits
/// that isn't a hash, an address, a path or part of a link.
fn tokens(text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(rest) = text.get(at..) else { break };
        let Some(start) = rest.find(token_char) else { break };
        let start = at + start;
        let len = text.get(start..).unwrap_or_default().find(|c: char| !token_char(c)).unwrap_or(text.len() - start);
        let mut end = start + len;
        at = end;
        while end > start && text.get(..end).is_some_and(|t| t.ends_with('.')) {
            end -= 1;
        }
        // A label given a value (`bh=…`, `key=…`): the value alone, the label read with what's
        // before it.
        let whole = text.get(start..end).unwrap_or_default();
        let start = match whole.find('=') {
            Some(k)
                if (1..=24).contains(&k)
                    && k + 1 < whole.len()
                    && whole.get(..k).is_some_and(|l| l.chars().all(|c| c.is_ascii_alphabetic() || c == '-' || c == '_')) =>
            {
                start + k + 1
            }
            _ => start,
        };
        let token = text.get(start..end).unwrap_or_default();
        if key_like(text, start..end, token) {
            out.push(Found { kind: Kind::Token, span: start..end, value: start..end });
        }
    }
    out
}

/// Whether `token`, at `span` of `text`, looks like a key.
fn key_like(text: &str, span: Range<usize>, token: &str) -> bool {
    let prefixed = PREFIXES.iter().any(|p| token.starts_with(p));
    let least = if prefixed { PREFIXED_LEAST } else { TOKEN_LEAST };
    if token.len() < least || token.len() > TOKEN_MOST {
        return false;
    }
    if !token.chars().any(|c| c.is_ascii_alphabetic()) || !token.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    // An address's or a message id's: next to an @.
    let before = text.get(..span.start).and_then(|b| b.chars().next_back());
    let after = text.get(span.end..).and_then(|a| a.chars().next());
    if before == Some('@') || after == Some('@') {
        return false;
    }
    // Part of a link (`https://…`, `www.…`) or of what's labelled a hash, on its line.
    let word_start = text.get(..span.start).map_or(0, |b| b.rfind(char::is_whitespace).map_or(0, |i| i + 1));
    let word = text.get(word_start..span.end).unwrap_or_default().to_lowercase();
    if word.contains("://") || word.starts_with("www.") || word.contains("mailto:") {
        return false;
    }
    let line_start = text.get(..span.start).map_or(0, |b| b.rfind('\n').map_or(0, |i| i + 1));
    let line_before = text.get(line_start..span.start).unwrap_or_default().to_lowercase();
    // What's just before it on its line, and how it starts (`sha256-…`).
    let mut near: String = line_before.chars().rev().take(24).collect::<Vec<_>>().into_iter().rev().collect();
    near.extend(token.chars().take(10).map(|c| c.to_ascii_lowercase()));
    if NOT_A_KEY.iter().any(|w| near.contains(w)) {
        return false;
    }
    if prefixed {
        return true;
    }
    // A hexadecimal hash, or a UUID.
    if token.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return false;
    }
    // A path or a file's name: a part between `/` and `.` that's a word.
    if token.contains(['/', '.']) && token.split(['/', '.']).any(|p| p.len() >= 4 && p.chars().all(|c| c.is_ascii_lowercase())) {
        return false;
    }
    entropy(token) >= ENTROPY_LEAST && !wordlike(token)
}

/// Shannon entropy of `s`, in bits per character.
fn entropy(s: &str) -> f64 {
    let mut counts = std::collections::HashMap::new();
    let mut n = 0u32;
    for c in s.chars() {
        *counts.entry(c).or_insert(0u32) += 1;
        n += 1;
    }
    let n = f64::from(n.max(1));
    counts.values().map(|&k| f64::from(k) / n).map(|p| -p * p.log2()).sum()
}

/// Whether `s` is words run together (`getAccountSettings2024`, `my-branch-name-2`): as many
/// vowels as words have, and few changes between capitals, small letters and digits. A key's
/// characters change kind at almost every other one.
fn wordlike(s: &str) -> bool {
    // Parts between `_`, `-`, `.` and `/`, each a number or a word in one case
    // (`IMG_20241221_HDR_portrait.jpg`, `report_final_v2`): a name, not a key.
    let parts: Vec<&str> = s.split(['_', '-', '.', '/']).filter(|p| !p.is_empty()).collect();
    let plain = |p: &&str| {
        let mut rest = p.chars().skip(1);
        p.chars().all(|c| c.is_ascii_digit())
            || p.chars().all(|c| c.is_ascii_uppercase())
            || (p.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && rest.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                && p.len() <= 12)
    };
    if parts.len() >= 3 && parts.iter().all(plain) {
        return true;
    }
    let alnum: Vec<char> = s.chars().filter(char::is_ascii_alphanumeric).collect();
    let letters: Vec<&char> = alnum.iter().filter(|c| c.is_ascii_alphabetic()).collect();
    if letters.is_empty() {
        return false;
    }
    let vowels = letters.iter().filter(|c| "aeiouAEIOU".contains(***c)).count();
    let class = |c: &char| {
        if c.is_ascii_uppercase() {
            0
        } else if c.is_ascii_lowercase() {
            1
        } else {
            2
        }
    };
    let changes = alnum.windows(2).filter(|w| class(&w[0]) != class(&w[1])).count();
    let vowel_share = vowels as f64 / letters.len() as f64;
    let change_share = changes as f64 / alnum.len().max(1) as f64;
    vowel_share >= 0.3 && change_share < 0.45
}

/// A string literal of a script's code: where it is, quotes and all, and its inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Literal {
    pub whole: Range<usize>,
    pub inner: Range<usize>,
    /// How it opens: `"`, `` ` `` or `#"` (with as many `#` as it has).
    pub open: String,
}

/// The string literals of Rhai code `code`, comments and characters skipped.
pub fn literals(code: &str) -> Vec<Literal> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => i = code.get(i..).and_then(|r| r.find('\n')).map_or(b.len(), |n| i + n),
            b'/' if b.get(i + 1) == Some(&b'*') => i = code.get(i + 2..).and_then(|r| r.find("*/")).map_or(b.len(), |n| i + 2 + n + 2),
            b'\'' => {
                let skip = if b.get(i + 1) == Some(&b'\\') { 4 } else { 3 };
                i += skip;
            }
            b'"' | b'`' => {
                let q = b[i];
                let mut j = i + 1;
                while j < b.len() && b[j] != q {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                let end = j.min(b.len());
                out.push(Literal { whole: i..(end + 1).min(b.len()), inner: i + 1..end, open: char::from(q).to_string() });
                i = end + 1;
            }
            b'#' if b.get(i + 1).is_some_and(|c| *c == b'#' || *c == b'"') => {
                let hashes = code.get(i..).map_or(0, |r| r.chars().take_while(|c| *c == '#').count());
                if b.get(i + hashes) != Some(&b'"') {
                    i += 1;
                    continue;
                }
                let close = format!("\"{}", "#".repeat(hashes));
                let inner_start = i + hashes + 1;
                let end = code.get(inner_start..).and_then(|r| r.find(&close)).map_or(b.len(), |n| inner_start + n);
                out.push(Literal { whole: i..(end + close.len()).min(b.len()), inner: inner_start..end, open: format!("{}\"", "#".repeat(hashes)) });
                i = end + close.len();
            }
            _ => i += 1,
        }
    }
    out
}

/// `code` with the credential `found` replaced by `secret("name")`: the literal that is it
/// wholly, or the part of a literal it is (`"Bearer " + secret("name")`, or `${secret("name")}`
/// inside a backtick string).
pub fn code_with_secret(code: &str, found: &Found, name: &str) -> String {
    let call = format!("secret(\"{name}\")");
    let lit = literals(code).into_iter().find(|l| l.inner.start <= found.value.start && found.value.end <= l.inner.end);
    let (Some(lit), Kind::PrivateKey | Kind::Jwt | Kind::Token) = (lit.clone(), found.kind) else {
        // A field's literal, quotes and all.
        let span = lit.map_or(found.span.clone(), |l| l.whole);
        return format!("{}{call}{}", code.get(..span.start).unwrap_or_default(), code.get(span.end..).unwrap_or_default());
    };
    let before = code.get(lit.inner.start..found.value.start).unwrap_or_default();
    let after = code.get(found.value.end..lit.inner.end).unwrap_or_default();
    let middle = if lit.open == "`" {
        format!("`{before}${{{call}}}{after}`")
    } else {
        let close = format!("\"{}", lit.open.trim_end_matches('"'));
        let quoted = |s: &str| format!("{}{s}{close}", lit.open);
        match (before.is_empty(), after.is_empty()) {
            (true, true) => call,
            (false, true) => format!("{} + {call}", quoted(before)),
            (true, false) => format!("{call} + {}", quoted(after)),
            (false, false) => format!("{} + {call} + {}", quoted(before), quoted(after)),
        }
    };
    format!("{}{middle}{}", code.get(..lit.whole.start).unwrap_or_default(), code.get(lit.whole.end..).unwrap_or_default())
}

/// `text` (what was said) with the credential `found` replaced by `secret("name")`: a field's
/// value with its quotes.
pub fn said_with_secret(text: &str, found: &Found, name: &str) -> String {
    format!("{}secret(\"{name}\"){}", text.get(..found.span.start).unwrap_or_default(), text.get(found.span.end..).unwrap_or_default())
}

/// The line `at` is on, from 1.
pub fn line_of(text: &str, at: usize) -> usize {
    text.get(..at).map_or(1, |b| b.matches('\n').count() + 1)
}
