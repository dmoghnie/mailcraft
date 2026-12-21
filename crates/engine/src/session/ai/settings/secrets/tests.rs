//! What's taken for a credential, and what isn't: the false alarms kept few on what mail and
//! chats are full of (message ids, hashes, links, paths, words run together).

use super::looks::{self, Kind};

/// A made-up key, `len` characters of letters and digits, the same for the same `seed`: no
/// real key, nor one any scanner takes for a real service's.
pub(crate) fn fake_key(seed: u64, len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut x = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (0..len)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            char::from(ALPHABET[((x >> 33) % ALPHABET.len() as u64) as usize])
        })
        .collect()
}

/// A made-up JSON Web Token: a header and a payload as JSON, in base64url, and a signature.
fn fake_jwt() -> String {
    let b64 = |s: &str| mailcraft_model::base64::encode(s.as_bytes()).trim_end_matches('=').replace('+', "-").replace('/', "_");
    format!("{}.{}.{}", b64(r#"{"alg":"HS256","typ":"JWT"}"#), b64(r#"{"sub":"1234567890","name":"Test"}"#), fake_key(9, 43))
}

fn kinds(text: &str) -> Vec<Kind> {
    looks::all(text).into_iter().map(|f| f.kind).collect()
}

#[test]
fn credentials_are_found_each_with_its_value() {
    let key = fake_key(1, 40);
    let block = format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n{}\n-----END OPENSSH PRIVATE KEY-----", fake_key(2, 64), fake_key(3, 64));
    let cases: Vec<(String, Kind, String)> = vec![
        (format!("Here it is: {{\"api_key\": \"{key}\", \"service\": \"scans\"}}"), Kind::Field, key.clone()),
        (format!("API_KEY={key}"), Kind::Field, key.clone()),
        (format!("my token is {key} thanks"), Kind::Token, key.clone()),
        (format!("use sk-{}", fake_key(4, 24)), Kind::Token, format!("sk-{}", fake_key(4, 24))),
        (format!("Authorization: Bearer {}", fake_jwt()), Kind::Jwt, fake_jwt()),
        (format!("the key:\n{block}\nthat's all"), Kind::PrivateKey, block.clone()),
        (r#"{"password": "correct horse battery staple"}"#.to_string(), Kind::Field, "correct horse battery staple".to_string()),
    ];
    for (text, kind, value) in cases {
        let f = looks::first(&text).unwrap_or_else(|| panic!("nothing found in {text}"));
        assert_eq!(f.kind, kind, "{text}");
        assert_eq!(&text[f.value.clone()], value, "{text}");
    }
}

/// What mail and chats hold all the time is never taken for a key.
#[test]
fn ordinary_text_holds_no_credential() {
    let ordinary = [
        "Message-ID: <CAH4kx9Zr7Lq2Vb8mN3pQ1wT6yE0uI5oP@mail.example.com>",
        "In-Reply-To: <20241221143052.8f9Kx2LmQ7rT4vB1nZ6w@studio.example>",
        "See https://example.com/track?id=8f9Kx2LmQ7rT4vB1nZ6wY3pH0sJ5dGqA&utm=mail for details",
        "Open www.example.com/a/8f9Kx2LmQ7rT4vB1nZ6wY3pH0sJ5dGqA",
        "SHA-256: 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
        "commit 3cea84cb9a1b2c3d4e5f60718293a4b5c6d7e8f9 on main",
        "DKIM-Signature: v=1; a=rsa-sha256; bh=47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=;",
        "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU= is the integrity hash",
        "The event's id is 550e8400-e29b-41d4-a716-446655440000",
        "Open /Users/someone/Projects/mailcraft/crates/engine/src/session/ai/assistant/script/web.rs",
        "Call getAccountSettingsForUser2024Handler from the module",
        "Write to zoe.storyboard2024@studio.example about mailcraft:m0123456789",
        "Invoice INV-2024-000123 for order 99812345 is due on 2024-12-31.",
        "My password: see the vault, it's the usual one",
        "Tracking 1Z999AA10123456784 shipped",
        r#"{"token_type": "Bearer", "expires_in": 3600, "scope": "read"}"#,
        r#"{"api_key": "<your api key>"}"#,
        "API_KEY=xxxxxxxxxxxxxxxxxxxxxxxx",
        r#"{"api_key": "YOUR_API_KEY_HERE"}"#,
        r#"{"secret": "The secret garden"}"#,
        "<img src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk\">",
        "Order IMG_20241221_143052_HDR_portrait_mode.jpg and report_final_v2_2024-12.pdf",
        "Please summarise what Zoe wants for Thursday's storyboard review, and draft a reply.",
    ];
    for text in ordinary {
        assert_eq!(kinds(text), [], "{text}");
    }
}

/// In a script's code: a key in a string, or given to a key's field, is found; a key read with
/// `secret("name")`, or given as a value worked out, isn't one.
#[test]
fn keys_in_code_are_found_in_its_strings() {
    let key = fake_key(5, 36);
    let held = [
        format!("let key = \"{key}\";\nhttp(#{{url: params.url, headers: #{{\"X-Key\": key}}}})"),
        format!("http(#{{url: u, headers: #{{Authorization: \"Bearer {key}\"}}}})"),
        "let body = #{api_key: \"q8Zr2Lm7Kx\"};".to_string(),
        format!("let h = `Bearer {key}`;"),
    ];
    for code in &held {
        assert_eq!(looks::in_code(code).len(), 1, "{code}");
    }
    let clean = [
        r#"let found = find_messages(#{query: "from:acme.example", limit: 50});"#,
        r#"http(#{url: "https://api.example/v1/items?page=2", headers: #{Authorization: "Bearer " + secret("postscan")}})"#,
        "let body = #{api_key: secret(\"postscan\"), token: params.token};",
        "// the key goes in secret(\"postscan\")\nlet r = parse_json(http(#{url: params.url}).body);",
    ];
    for code in clean {
        assert_eq!(looks::in_code(code), [], "{code}");
    }
}

/// A key moved out of code leaves code that reads it with `secret("name")`, whatever the
/// string it was in.
#[test]
fn a_key_in_code_is_replaced_by_its_secret() {
    let key = fake_key(6, 36);
    let cases = [
        (format!("let k = \"{key}\";"), "let k = secret(\"scan\");".to_string()),
        (format!("let h = \"Bearer {key}\";"), "let h = \"Bearer \" + secret(\"scan\");".to_string()),
        (format!("let h = \"{key}:x\";"), "let h = secret(\"scan\") + \":x\";".to_string()),
        (format!("let h = `Bearer {key}`;"), "let h = `Bearer ${secret(\"scan\")}`;".to_string()),
        (format!("let b = #{{api_key: \"{key}\"}};"), "let b = #{api_key: secret(\"scan\")};".to_string()),
    ];
    for (code, want) in cases {
        let found = looks::in_code(&code).into_iter().next().expect("a key");
        assert_eq!(looks::code_with_secret(&code, &found, "scan"), want);
    }
    let said = format!("here: {{\"api_key\": \"{key}\"}}");
    let found = looks::first(&said).expect("a key");
    assert_eq!(looks::said_with_secret(&said, &found, "scan"), "here: {\"api_key\": secret(\"scan\")}");
}

/// Text cut off anywhere in what's looked for (a block's start, a token's, a field's quote, a
/// raw string's) is looked through without a panic.
#[test]
fn text_cut_off_anywhere_is_looked_through() {
    let whole = format!(
        "-----BEGIN RSA PRIVATE KEY-----\n{k}\n-----END RSA PRIVATE KEY----- eyJhbGciOi.eyJzdWIiOi.{k} {{\"api_key\": \"{k}\"}} let a = #\"{k}\"#; `x ${{y}} {k}` 'c' /* {k} */ // {k}\nAPI_KEY={k} é",
        k = fake_key(7, 40)
    );
    for (at, _) in whole.char_indices() {
        let _ = super::credentials_against(&whole[..at]);
        let _ = super::credentials_against(&whole[at..]);
    }
}

proptest::proptest! {
    #[test]
    fn any_text_is_looked_through_without_a_panic(text in "[ -~\\n\u{e9}\u{27e6}]{0,300}") {
        let _ = super::credentials_against(&text);
    }
}
