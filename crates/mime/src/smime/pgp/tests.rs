use super::*;

const SIGNED: &str = "From: Bo <bo@studio.example>\r\nSubject: Hi\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/signed; micalg=pgp-sha256; protocol=\"application/pgp-signature\"; boundary=\"b1\"\r\n\r\n\
This is an OpenPGP/MIME signed message.\r\n--b1\r\nContent-Type: text/plain\r\n\r\nHello\r\n\r\n--b1\r\n\
Content-Type: application/pgp-signature; name=signature.asc\r\n\r\n-----BEGIN PGP SIGNATURE-----\r\n\r\niQ\r\n-----END PGP SIGNATURE-----\r\n--b1--\r\n";

const ENCRYPTED: &str = "From: Bo <bo@studio.example>\r\nSubject: [...]\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=\"e1\"\r\n\r\n\
--e1\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\r\n--e1\r\n\
Content-Type: application/octet-stream; name=\"encrypted.asc\"\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n\r\nhQ\r\n-----END PGP MESSAGE-----\r\n--e1--\r\n";

#[test]
fn pgp_mime_is_told_from_the_rest() {
    let Protection::Signed { content, signature } = protection(SIGNED.as_bytes()) else { panic!() };
    assert_eq!(content, b"Content-Type: text/plain\r\n\r\nHello\r\n");
    assert!(signature.starts_with(b"-----BEGIN PGP SIGNATURE-----"));
    // Stored with bare LFs, it's still what was signed; the protocol in another case too.
    let lf = SIGNED.replace("\r\n", "\n").replace("application/pgp-signature\"", "Application/PGP-Signature\"");
    assert!(matches!(protection(lf.as_bytes()), Protection::Signed { content, .. } if content == b"Content-Type: text/plain\r\n\r\nHello\r\n"));
    let Protection::Encrypted(body) = protection(ENCRYPTED.as_bytes()) else { panic!() };
    assert!(body.starts_with(b"-----BEGIN PGP MESSAGE-----"));
    // Header names and values in any case.
    let shouting = ENCRYPTED
        .replace(
            "Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"",
            "CONTENT-TYPE: MULTIPART/ENCRYPTED; PROTOCOL=\"APPLICATION/PGP-ENCRYPTED\"",
        )
        .replace("Content-Type: application/octet-stream", "content-type: Application/Octet-Stream");
    assert!(matches!(protection(shouting.as_bytes()), Protection::Encrypted(_)), "{shouting}");
    // S/MIME isn't PGP, and a PGP/MIME message inside another multipart is an attachment.
    assert_eq!(protection(SIGNED.replace("pgp-signature\";", "pkcs7-signature\";").as_bytes()), Protection::None);
    assert_eq!(super::super::protection(SIGNED.as_bytes()), super::super::Protection::None);
    let wrapped = format!(
        "From: a@b.example\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n--m\r\n{}\r\n--m--\r\n",
        &ENCRYPTED[ENCRYPTED.find("Content-Type").unwrap_or(0)..]
    );
    assert_eq!(protection(wrapped.as_bytes()), Protection::None);
    // No signature part, no encrypted part: nothing.
    assert_eq!(protection(SIGNED.replace("application/pgp-signature; name", "text/plain; name").as_bytes()), Protection::None);
}

#[test]
fn inline_pgp_counts_in_a_text_alone() {
    let inline = "From: a@b.example\r\nContent-Type: text/plain; charset=ISO-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n\
-----BEGIN PGP MESSAGE-----\r\n\r\nhQ=3D\r\n-----END PGP MESSAGE-----\r\n";
    let Protection::Inline { body, charset, html: false } = protection(inline.as_bytes()) else { panic!() };
    assert!(body.starts_with(b"-----BEGIN PGP MESSAGE-----\r\n\r\nhQ=\r\n"), "transfer encoding undone");
    assert_eq!(charset, "iso-8859-1");
    // No Content-Type at all is text too; a block quoted inside a line isn't one.
    assert!(matches!(
        protection(b"From: a@b.example\r\n\r\n-----BEGIN PGP SIGNED MESSAGE-----\r\nHash: SHA256\r\n\r\nhi\r\n"),
        Protection::Inline { .. }
    ));
    assert_eq!(protection(b"From: a@b.example\r\n\r\nsee > -----BEGIN PGP MESSAGE-----\r\n"), Protection::None);
    let e = text_entity("caf\u{e9}\n".as_bytes(), "iso-8859-1");
    assert_eq!(e, "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\ncaf\u{e9}\r\n".as_bytes());
    assert!(String::from_utf8_lossy(&text_entity(&[0x63, 0xE9], "x\r\nBcc: evil")).starts_with("Content-Type: text/plain; charset=xBcc:evil\r\n"));
}

/// A PGP message as armor writes it.
const BLOCK: &str = "-----BEGIN PGP MESSAGE-----\n\nhQEMA+/9xyz=\nab12\n=P4yT\n-----END PGP MESSAGE-----\n";

/// A message from Ana whose root is `content_type` (with the header fields after it) and body.
fn message(content_type: &str, body: &str) -> Vec<u8> {
    format!("From: Ana <ana@posteo.example>\r\nMIME-Version: 1.0\r\nContent-Type: {content_type}\r\n\r\n{body}").into_bytes()
}

/// `text` in base64, in lines of 76.
fn base64_lines(text: &str) -> String {
    let b = encodify::base64::STANDARD.encode(text.as_bytes());
    b.as_bytes().chunks(76).map(|c| format!("{}\r\n", String::from_utf8_lossy(c))).collect()
}

/// `text` in quoted-printable (an `=` written `=3D`, lines as they are).
fn qp(text: &str) -> String {
    text.replace('=', "=3D").replace('\n', "\r\n")
}

/// Both versions of one text, `multipart/alternative`.
fn alternative(plain: &str, html: &str) -> Vec<u8> {
    message(
        "multipart/alternative; boundary=\"alt\"",
        &format!(
            "--alt\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}\r\n\
--alt\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}--alt--\r\n",
            qp(plain),
            base64_lines(html)
        ),
    )
}

/// Gmail's way with a text: each line a `<div>`, an empty one `<div><br></div>`.
fn gmail_html(text: &str) -> String {
    let lines: String = text.lines().map(|l| if l.is_empty() { "<div><br></div>".to_string() } else { format!("<div>{l}</div>") }).collect();
    format!("<div dir=\"ltr\">{lines}</div>")
}

/// Whether `body` holds `block`'s lines one after another, each exactly as it was.
fn holds_lines(body: &[u8], block: &str) -> bool {
    let body = String::from_utf8_lossy(body).replace("\r\n", "\n");
    body.contains(block)
}

#[test]
fn inline_pgp_is_read_in_html_base64_and_alternative() {
    let inline_of = |raw: &[u8]| match protection(raw) {
        Protection::Inline { body, charset, html } => Some((body, charset, html)),
        _ => None,
    };
    // A plain text in base64.
    let b64 = message("text/plain; charset=ISO-8859-1\r\nContent-Transfer-Encoding: base64", &base64_lines(&format!("Hi\n{BLOCK}")));
    let (body, charset, html) = inline_of(&b64).expect("a base64 text");
    assert!(holds_lines(&body, BLOCK) && charset == "iso-8859-1" && !html);
    // An HTML text: the block in a `<pre>`, and Gmail's `<div>`s and `<br>`s.
    let pre = message("text/html; charset=UTF-8", &format!("<p>Hi Bo,</p><pre>{BLOCK}</pre><p>Ana</p>"));
    let (body, charset, html) = inline_of(&pre).expect("a <pre>");
    assert!(holds_lines(&body, BLOCK) && charset == "utf-8" && html, "{}", String::from_utf8_lossy(&body));
    let br = format!("<div dir=\"ltr\">Hi Bo,<br><br>{}</div>", BLOCK.replace('\n', "<br>"));
    let (body, _, html) = inline_of(&message("text/html", &br)).expect("<br>s");
    assert!(holds_lines(&body, BLOCK) && html, "{}", String::from_utf8_lossy(&body));
    let divs = message("text/html; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable", &qp(&gmail_html(&format!("Hi Bo,\n\n{BLOCK}"))));
    let (body, _, _) = inline_of(&divs).expect("<div>s");
    assert!(holds_lines(&body, BLOCK), "{}", String::from_utf8_lossy(&body));
    // Both versions: the plain one (quoted-printable) when it holds the block…
    let both = alternative(&format!("Hi Bo,\n\n{BLOCK}"), &gmail_html(&format!("Hi Bo,\n\n{BLOCK}")));
    let (body, charset, html) = inline_of(&both).expect("both versions");
    assert!(holds_lines(&body, BLOCK) && charset == "utf-8" && !html, "the plain version");
    // …else the HTML one.
    let html_only = alternative("Hi Bo, see the HTML.\n", &format!("<pre>{BLOCK}</pre>"));
    let (body, _, html) = inline_of(&html_only).expect("the HTML version");
    assert!(holds_lines(&body, BLOCK) && html);
    // Each is worth opening; an ordinary HTML message and a quoted block aren't.
    for raw in [&b64, &pre, &divs, &both, &html_only] {
        assert!(may_carry(raw), "{}", String::from_utf8_lossy(raw));
    }
    let plain_html = message("text/html", "<p>Hello, see -----BEGIN PGP MESSAGE----- below</p>");
    let quoted = message("text/html", &format!("<p>You wrote:</p><blockquote><pre>{BLOCK}</pre></blockquote>"));
    let quoted_alt = alternative(&format!("> {}", BLOCK.replace('\n', "\n> ")), &format!("<blockquote>{}</blockquote>", gmail_html(BLOCK)));
    for raw in [&plain_html, &quoted, &quoted_alt, &message("text/html", "<p>Hello</p>")] {
        assert_eq!(protection(raw), Protection::None, "{}", String::from_utf8_lossy(raw));
        assert!(!may_carry(raw), "{}", String::from_utf8_lossy(raw));
    }
    // Both versions with something else beside them, or inside a mixed message: an attachment.
    let third = String::from_utf8_lossy(&both).replace("--alt--", "--alt\r\nContent-Type: image/png\r\n\r\nPNG\r\n--alt--");
    assert_eq!(protection(third.as_bytes()), Protection::None);
    let mixed = String::from_utf8_lossy(&both).replace("multipart/alternative", "multipart/mixed");
    assert_eq!(protection(mixed.as_bytes()), Protection::None);
}

/// Found in review: an HTML text naming a PGP block whose lines were in a thousand quotes one
/// in another was converted with a thousand `> ` before each line (a megabyte and a half took
/// over half a minute and nearly 3 GB, each time the message was looked at). Past what quotes,
/// lists and headings may write before a line, it isn't read for a block; one above a reply
/// quoted as deep as threads are is read as before.
#[test]
fn html_nested_a_thousand_deep_is_not_converted_for_a_block() {
    let lines = "x<br>".repeat(2000);
    let deep = [
        "<blockquote>".repeat(990),
        "<ul><li>".repeat(500),
        "<h6><div>".repeat(150),
        "<dl><dd>".repeat(500),
        "<ol start=-9223372036854775807><li>".repeat(4),
        // Closing tags that close nothing (`</blockquote>` past an `<object>`) leave each open.
        "<blockquote><object></blockquote>".repeat(500),
    ];
    for open in deep {
        let html = format!("<p>BEGIN PGP </p>{open}{lines}");
        let text = crate::html::html_to_block_text(&html);
        assert!(text.len() <= html.len(), "{} bytes of text from {} of HTML: {:?}", text.len(), html.len(), &open[..20]);
        let raw = message("text/html", &format!("<pre>{BLOCK}</pre>{open}{lines}"));
        assert_eq!(protection(&raw), Protection::None);
        assert!(!may_carry(&raw));
    }
    // A block above a reply quoted thirty deep, in lists: read.
    let thread = message("text/html", &format!("<pre>{BLOCK}</pre>{}<ul><li>{lines}", "<blockquote>".repeat(30)));
    assert!(matches!(protection(&thread), Protection::Inline { body, html: true, .. } if holds_lines(&body, BLOCK)));
    assert!(may_carry(&thread));
}

/// Found while fixing the one above: a table laid out side by side pads each line to the width the
/// block is looked for at, 2000, so a table of a megabyte and a half of short lines came to
/// over half a gigabyte of text, and 48 tables one in another took most of a minute. A table's
/// cells are read one after another, each on its own lines; a block in one is found whole.
#[test]
fn html_tables_are_read_cell_after_cell_for_a_block() {
    let lines = "x<br>".repeat(2000);
    for open in ["<table><tr><td>".to_string(), "<table><tr><td>".repeat(48), "<table><tr><td>a</td><td>".to_string()] {
        let html = format!("<p>BEGIN PGP </p>{open}{lines}");
        let text = crate::html::block_text_converted(&html);
        assert!(text.len() <= html.len(), "{} bytes of text from {} of HTML: {open:?}", text.len(), html.len());
    }
    let cells = format!("<table><tr><td>Hi Bo,</td><td>{}</td><td>Ana</td></tr></table>", BLOCK.replace('\n', "<br>"));
    let raw = message("text/html", &cells);
    assert!(matches!(protection(&raw), Protection::Inline { body, html: true, .. } if holds_lines(&body, BLOCK)));
    assert!(may_carry(&raw));
}

#[test]
fn keys_a_message_carries_are_found() {
    let raw = "From: Ana <ana@posteo.example>\r\nAutocrypt: addr=ana@posteo.example; keydata=\r\n AQID\r\n BAUG\r\nautocrypt: addr=x@y.example; keydata=Bw==\r\n\
Content-Type: multipart/mixed; boundary=m\r\n\r\n--m\r\nContent-Type: text/plain\r\n\r\nMy key\r\n--m\r\n\
Content-Type: application/pgp-keys; name=\"ana.asc\"\r\n\r\n-----BEGIN PGP PUBLIC KEY BLOCK-----\r\n-----END PGP PUBLIC KEY BLOCK-----\r\n--m--\r\n";
    assert_eq!(autocrypt(raw.as_bytes()), ["addr=ana@posteo.example; keydata= AQID BAUG", "addr=x@y.example; keydata=Bw=="]);
    let keys = key_parts(raw.as_bytes());
    assert_eq!(keys.len(), 1);
    assert!(keys[0].starts_with(b"-----BEGIN PGP PUBLIC KEY BLOCK-----"));
    assert!(autocrypt(b"From: a@b\r\n\r\nAutocrypt: addr=a@b; keydata=AQID\r\n").is_empty(), "the body isn't the header");
    // What's worth opening, from the header (and a text's own bytes).
    assert!(may_carry(raw.as_bytes()) && may_carry(SIGNED.as_bytes()) && may_carry(ENCRYPTED.as_bytes()));
    assert!(may_carry(b"From: a@b\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n"));
    let attached = raw.replace("Autocrypt", "X-Other");
    assert!(may_carry(attached.as_bytes()), "an attached key");
    assert!(!may_carry(b"From: a@b\r\nContent-Type: text/plain\r\n\r\nHello\r\n"));
    assert!(!may_carry(b"From: a@b\r\nContent-Type: text/html\r\n\r\n<p>Hello</p>\r\n"));
    let pictures = format!(
        "From: a@b\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n--m\r\n{}\r\napplication/pgp-keys\r\n--m--\r\n",
        "A".repeat(KEYS_LOOKED_MAX)
    );
    assert!(!may_carry(pictures.as_bytes()), "a big message isn't read through");
}

#[test]
fn protected_mail_is_written_as_pgp_mime() {
    let raw = b"Autocrypt: addr=riley@studio.example; keydata=\r\n AQID\r\nFrom: Riley <riley@studio.example>\r\nTo: ana@posteo.example\r\nSubject: Plan\r\nMIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=utf-8\r\n\r\nThe plan.\r\n";
    let mut signed_over = Vec::new();
    let mut sign = |e: &[u8]| {
        signed_over = e.to_vec();
        Ok(b"-----BEGIN PGP SIGNATURE-----\n\nsig\n-----END PGP SIGNATURE-----\n".to_vec())
    };
    let mut encrypted = Vec::new();
    let mut encrypt = |e: &[u8]| {
        encrypted = e.to_vec();
        Ok(b"-----BEGIN PGP MESSAGE-----\n\nmsg\n-----END PGP MESSAGE-----\n".to_vec())
    };
    let sent = protect(raw, Some(&mut sign), Some(&mut encrypt), true, "=_b1").unwrap();
    let text = String::from_utf8_lossy(&sent).to_string();
    assert!(text.contains("Subject: [...]") && !text.contains("The plan"), "{text}");
    let Protection::Encrypted(body) = protection(&sent) else { panic!("{text}") };
    assert!(body.starts_with(b"-----BEGIN PGP MESSAGE-----\r\n"));
    // What was encrypted is the signed message, which reads back as what was signed.
    let inner = super::super::with_entity(&sent, &encrypted);
    let Protection::Signed { content, signature } = protection(&inner) else { panic!("{}", String::from_utf8_lossy(&inner)) };
    assert_eq!(content, signed_over, "the signature covers exactly what's there");
    assert!(text.contains("Autocrypt: addr=riley") && !String::from_utf8_lossy(&encrypted).contains("Autocrypt"), "the key goes outside only");
    assert!(signature.starts_with(b"-----BEGIN PGP SIGNATURE-----\r\n"));
    let read = crate::parse(&super::super::with_entity_protected(&inner, &content).0).expect("the message parses");
    assert_eq!(read.subject, "Plan");
    assert_eq!(read.text.trim(), "The plan.");
    assert!(read.attachments.is_empty());
    // Signed only.
    let s = protect(raw, Some(&mut |_: &[u8]| Ok(b"sig".to_vec())), None, true, "=_b2").unwrap();
    assert!(String::from_utf8_lossy(&s).contains("Subject: Plan"));
    assert!(matches!(protection(&s), Protection::Signed { .. }));
    assert!(is_pgp_part("application/pgp-signature", "signature.asc") && is_pgp_part("application/octet-stream", "Encrypted.asc"));
    assert!(super::super::is_smime_part("application/pgp-encrypted", ""));
}

#[test]
fn junk_never_panics() {
    for raw in [
        "",
        "\r\n\r\n",
        "Content-Type: multipart/signed; protocol=\"application/pgp-signature\"; boundary=x\r\n\r\n--x",
        "Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"\r\n\r\n",
        "Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=x\r\n\r\n--x\r\n--x--",
        "\r\n-----BEGIN PGP MESSAGE-----",
        "Autocrypt:\r\nAutocrypt",
    ] {
        let _ = protection(raw.as_bytes());
        let _ = autocrypt(raw.as_bytes());
        let _ = key_parts(raw.as_bytes());
        let _ = text_entity(raw.as_bytes(), raw);
    }
}

mod round_trip {
    use super::*;
    use proptest::prelude::*;

    /// How a block is sent: as a text in quoted-printable or base64, in an HTML `<pre>` or
    /// Gmail's `<div>`s and `<br>`s, or as both versions of one text.
    fn sent(way: u8, text: &str) -> Vec<u8> {
        match way {
            0 => message("text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable", &qp(text)),
            1 => message("text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64", &base64_lines(text)),
            2 => message("text/html; charset=UTF-8", &format!("<pre>{text}</pre>")),
            3 => message("text/html; charset=UTF-8\r\nContent-Transfer-Encoding: base64", &base64_lines(&gmail_html(text))),
            _ => alternative(text, &gmail_html(text)),
        }
    }

    proptest! {
        /// Armor-like lines among words, sent any of these ways: found, every line of the block
        /// exactly as it was.
        #[test]
        fn a_block_comes_out_as_it_went_in(
            armor in proptest::collection::vec("[A-Za-z0-9+/=]{1,64}", 1..12),
            before in proptest::collection::vec("[A-Za-z][A-Za-z0-9 ,.]{0,60}[A-Za-z.]", 0..4),
            after in proptest::collection::vec("[A-Za-z][A-Za-z0-9 ,.]{0,60}[A-Za-z.]", 0..4),
            way in 0u8..5,
        ) {
            let block = format!("-----BEGIN PGP MESSAGE-----\n\n{}\n-----END PGP MESSAGE-----\n", armor.join("\n"));
            let text = format!("{}{block}{}", before.iter().map(|l| format!("{l}\n\n")).collect::<String>(), after.join("\n\n"));
            let raw = sent(way, &text);
            let Protection::Inline { body, .. } = protection(&raw) else {
                return Err(TestCaseError::fail(format!("not found: {}", String::from_utf8_lossy(&raw))));
            };
            prop_assert!(holds_lines(&body, &block), "{:?}", String::from_utf8_lossy(&body));
            prop_assert!(may_carry(&raw));
        }
    }
}
