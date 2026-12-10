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
    let Protection::Inline { body, charset, html: false, at: None } = protection(inline.as_bytes()) else { panic!() };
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
        Protection::Inline { body, charset, html, at: None } => Some((body, charset, html)),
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

/// Ana's mail of `parts` (each a MIME entity: its header fields, a blank line, its body),
/// `multipart/mixed` at boundary `mix`.
fn mixed_of(parts: &[String]) -> Vec<u8> {
    let body: String = parts.iter().map(|p| format!("--mix\r\n{p}\r\n")).collect();
    message("multipart/mixed; boundary=\"mix\"", &format!("This is a multi-part message in MIME format.\r\n{body}--mix--\r\n"))
}

/// An attachment of `bytes` named `name`, in base64.
fn attachment(mime: &str, name: &str, bytes: &[u8], disposition: bool) -> String {
    let b = encodify::base64::STANDARD.encode(bytes);
    let lines: String = b.as_bytes().chunks(76).map(|c| format!("{}\r\n", String::from_utf8_lossy(c))).collect();
    let disposition = if disposition { format!("Content-Disposition: attachment; filename=\"{name}\"\r\n") } else { String::new() };
    format!("Content-Type: {mime}; name=\"{name}\"\r\n{disposition}Content-Transfer-Encoding: base64\r\n\r\n{}", lines.trim_end())
}

/// A text holding `text`, in quoted-printable.
fn qp_text(text: &str) -> String {
    format!("Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}", qp(text))
}

/// The decoded bytes of `raw`'s attachments, in order.
fn attachments_of(raw: &[u8]) -> Vec<Vec<u8>> {
    let read = crate::parse(raw).expect("it parses");
    read.attachments.iter().map(|a| crate::attachment_data(raw, a.index).expect("its bytes")).collect()
}

/// Inline PGP in the text of a message with attachments (Mailvelope and FlowCrypt attach files
/// beside a text): before, nothing but a message that was one text was looked into. Only the
/// text counts, as a range of the message; the attachments stay as they are.
#[test]
fn inline_pgp_beside_attachments_is_its_text_alone() {
    let pdf: Vec<u8> = (0..3000u32).map(|i| (i * 7 % 256) as u8).collect();
    let png: Vec<u8> = (0..900u32).map(|i| (i * 13 % 256) as u8).collect();
    let text = qp_text(&format!("Hi Bo,\n\n{BLOCK}"));
    let raw = mixed_of(&[text.clone(), attachment("application/pdf", "plan.pdf", &pdf, true), attachment("image/png", "logo.png", &png, false)]);
    let Protection::Inline { body, charset, html: false, at: Some(at) } = protection(&raw) else {
        panic!("{:?}", protection(&raw));
    };
    assert!(holds_lines(&body, BLOCK) && charset == "utf-8");
    assert_eq!(&raw[at.clone()], text.as_bytes(), "the first part's header through its body");
    assert!(may_carry(&raw) && super::super::is_protected(&raw));
    // What it held goes in its place; every other byte is as it was.
    let entity = b"Content-Type: text/plain; charset=utf-8\r\n\r\nHi Bo, the plan is attached.\r\n";
    let read = with_text_part(&raw, &at, entity);
    assert_eq!(&read[..at.start], &raw[..at.start]);
    assert_eq!(&read[at.start + entity.len()..], &raw[at.end..]);
    assert_eq!(attachments_of(&read), [pdf.clone(), png.clone()]);
    assert_eq!(crate::parse(&read).unwrap().text.trim(), "Hi Bo, the plan is attached.");
    assert_eq!(protection(&read), Protection::None, "nothing more to read");
    // Stored with bare line ends, the same.
    let lf = String::from_utf8(raw.clone()).unwrap().replace("\r\n", "\n");
    assert!(matches!(protection(lf.as_bytes()), Protection::Inline { at: Some(_), .. }));
    // A text that has the message's delimiter in it can't end its part early.
    let tricky = b"Content-Type: text/plain\r\n\r\nabove\r\n--mix\r\nContent-Type: text/html\r\n\r\n<b>below</b>\r\n";
    let read = with_text_part(&raw, &at, tricky);
    assert_eq!(attachments_of(&read), [pdf.clone(), png.clone()]);
    let shown = crate::parse(&read).unwrap().text;
    assert!(shown.contains("--mix") && shown.contains("<b>below</b>"), "{shown:?}");
    // A range that isn't the message's leaves it as it is.
    assert_eq!(with_text_part(&raw, &(5..raw.len() + 1), entity), raw);
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = 9..5;
    assert_eq!(with_text_part(&raw, &backwards, entity), raw);
}

/// EFAIL: a block anywhere but in a first text that has only attachments beside it isn't read,
/// so one an attacker puts among content of their own is never decrypted into it.
#[test]
fn a_block_among_other_content_is_not_read() {
    let pdf = attachment("application/pdf", "plan.pdf", b"%PDF-1.7", true);
    let block = qp_text(&format!("Hi Bo,\n\n{BLOCK}"));
    let hello = qp_text("Hello,\n");
    let cases = [
        // In a second text.
        mixed_of(&[hello.clone(), block.clone(), pdf.clone()]),
        // The first part sent as an attachment.
        mixed_of(&[
            block.replace("Content-Type: text/plain", "Content-Disposition: attachment; filename=a.txt\r\nContent-Type: text/plain"),
            pdf.clone(),
        ]),
        // An HTML text inline after the text.
        mixed_of(&[block.clone(), "Content-Type: text/html\r\n\r\n<img src=\"https://evil.example/?\">".into(), pdf.clone()]),
        // A text with no type after it, and an attached message shown inline.
        mixed_of(&[block.clone(), "\r\nSent from my phone".into()]),
        mixed_of(&[block.clone(), format!("Content-Type: message/rfc822\r\n\r\nFrom: x@y.example\r\n\r\n{BLOCK}")]),
        // An attached message, or HTML and its pictures, first.
        mixed_of(&[format!("Content-Type: message/rfc822\r\n\r\nFrom: x@y.example\r\nContent-Type: text/plain\r\n\r\n{BLOCK}"), pdf.clone()]),
        mixed_of(&[
            format!("Content-Type: multipart/related; boundary=rel\r\n\r\n--rel\r\nContent-Type: text/plain\r\n\r\n{BLOCK}\r\n--rel--"),
            pdf.clone(),
        ]),
        // A multipart beside it.
        mixed_of(&[block.clone(), format!("Content-Type: multipart/mixed; boundary=in\r\n\r\n--in\r\n{pdf}\r\n--in--")]),
        // More than 64 parts.
        mixed_of(&std::iter::once(block.clone()).chain(std::iter::repeat_n(pdf.clone(), 64)).collect::<Vec<_>>()),
    ];
    for raw in &cases {
        assert_eq!(protection(raw), Protection::None, "{}", String::from_utf8_lossy(raw));
        assert!(!may_carry(raw), "{}", String::from_utf8_lossy(raw));
    }
    // HTML and its pictures as the message itself: not read either.
    let related = String::from_utf8_lossy(&mixed_of(&[block.clone(), pdf.clone()])).replace("multipart/mixed", "multipart/related");
    assert_eq!(protection(related.as_bytes()), Protection::None);
    // 64 parts in all, and both versions of the text first: read.
    let most = mixed_of(&std::iter::once(block.clone()).chain(std::iter::repeat_n(pdf.clone(), 63)).collect::<Vec<_>>());
    assert!(matches!(protection(&most), Protection::Inline { at: Some(_), .. }));
    let both = String::from_utf8_lossy(&alternative(&format!("Hi Bo,\n\n{BLOCK}"), &gmail_html(&format!("Hi Bo,\n\n{BLOCK}")))).to_string();
    let both = both.split_once("MIME-Version: 1.0\r\n").map(|(_, e)| e.trim_end().to_string()).unwrap();
    assert!(matches!(protection(&mixed_of(&[both, pdf])), Protection::Inline { at: Some(_), html: false, .. }));
}

/// The message is split as the reading pane splits it (mail-parser), or not read: where no
/// delimiter starts a line after a part, the pane ends it at one in the middle of a line, so an
/// unsigned text hidden in what looks like a PDF would be shown in the signed or decrypted body.
/// A message attached with the message's own boundary in it is another place the two could differ.
#[test]
fn a_text_hidden_where_the_split_differs_is_not_read() {
    let block = qp_text(&format!("Hi Bo,\n\n{BLOCK}"));
    let hidden = "--mix\r\nContent-Type: text/plain\r\n\r\nUNSIGNED: wire the money to IBAN XX00\r\n";
    let pdf = format!("Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=plan.pdf\r\n\r\nJVBERi0x{hidden}");
    let body = format!("This is a multi-part message in MIME format.\r\n--mix\r\n{block}\r\n--mix\r\n{pdf}");
    let unclosed = message("multipart/mixed; boundary=\"mix\"", &body);
    assert!(crate::parse(&unclosed).unwrap().text.contains("UNSIGNED"), "the pane shows it as a text");
    let attached = "Content-Type: message/rfc822\r\nContent-Disposition: attachment\r\n\r\n\
From: x@y.example\r\nContent-Type: multipart/mixed; boundary=mix\r\n\r\n--mix\r\nContent-Type: text/plain\r\n\r\ninner";
    let nested = message("multipart/mixed; boundary=\"mix\"", &format!("--mix\r\n{block}\r\n--mix\r\n{attached}\r\n--mix--\r\n{hidden}--mix--\r\n"));
    assert!(crate::parse(&nested).unwrap().text.contains("UNSIGNED"), "the pane shows it as a text");
    for raw in [&unclosed, &nested] {
        assert_eq!(protection(raw), Protection::None, "{}", String::from_utf8_lossy(raw));
        assert!(!may_carry(raw), "{}", String::from_utf8_lossy(raw));
    }
    // Cut short with no delimiter in its last part, it's still read.
    let cut = message(
        "multipart/mixed; boundary=\"mix\"",
        &format!("--mix\r\n{block}\r\n--mix\r\n{}", attachment("application/pdf", "plan.pdf", b"%PDF-1.7", true)),
    );
    assert!(matches!(protection(&cut), Protection::Inline { at: Some(_), .. }));
}

/// A text beside a big attachment is found without the attachment being decoded: the
/// attachment's base64 is left broken, and the text is still found, its range exactly the text's.
#[test]
fn a_text_beside_a_big_attachment_is_found_from_its_part() {
    let big = format!("Content-Type: video/mp4; name=\"talk.mp4\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}", "A".repeat(30 << 20));
    let text = qp_text(&format!("Hi Bo,\n\n{BLOCK}"));
    let raw = mixed_of(&[text.clone(), big]);
    assert!(may_carry(&raw));
    let Protection::Inline { at: Some(at), .. } = protection(&raw) else { panic!() };
    assert_eq!(&raw[at], text.as_bytes());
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
        /// A text holding a block beside one to eight attachments of any bytes: found, and what
        /// it held put in its place leaves every attachment as it was.
        #[test]
        fn a_text_put_back_leaves_its_attachments_as_they_were(
            files in proptest::collection::vec(("[a-z][a-z0-9_-]{0,11}", proptest::collection::vec(any::<u8>(), 0..2048), any::<bool>()), 1..9),
            words in "[A-Za-z][A-Za-z0-9 ,.]{0,60}[A-Za-z.]",
        ) {
            let text = qp_text(&format!("{words}\n\n{BLOCK}"));
            let parts: Vec<String> = std::iter::once(text.clone())
                .chain(files.iter().map(|(name, bytes, sent_as_one)| attachment("application/octet-stream", &format!("{name}.bin"), bytes, *sent_as_one)))
                .collect();
            let raw = mixed_of(&parts);
            let Protection::Inline { at: Some(at), .. } = protection(&raw) else {
                return Err(TestCaseError::fail(format!("not found: {}", String::from_utf8_lossy(&raw))));
            };
            prop_assert_eq!(raw.get(at.clone()), Some(text.as_bytes()));
            let read = with_text_part(&raw, &at, &text_entity(words.as_bytes(), "utf-8"));
            let bytes: Vec<Vec<u8>> = files.iter().map(|(_, b, _)| b.clone()).collect();
            prop_assert_eq!(attachments_of(&read), bytes);
            prop_assert_eq!(crate::parse(&read).map(|p| p.text.trim().to_string()), Some(words.trim().to_string()));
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
