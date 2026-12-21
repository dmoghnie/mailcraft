//! A document filed as a message (fork issue 228): a file MailCraft's AI puts into a mail folder,
//! wrapped in a message that carries it. Nobody sent it, so nothing in it reads as someone's
//! mailbox:
//!
//! - `From` names the source for the list ("PostScan Mail") over an address of MailCraft's own
//!   under `.invalid`, the top-level domain reserved for names that never resolve (RFC 2606,
//!   RFC 6761): `postscan-mail@filed.mailcraft.invalid`. It can't be mistaken for an address the
//!   source writes from, mail to it can't be delivered anywhere, and each source keeps an address
//!   of its own, so search and rules can tell the sources apart.
//! - No `Reply-To`: there's no one to answer. A reply to one drops the address
//!   ([`is_filed_address`], `reply.rs`), and opens with nobody to send to.
//! - [`FILED_HEADER`] marks it for any program reading the folder: `source-slug; id=…`.
//!
//! The header is only ever written: MailCraft knows what it filed from its own list, never from
//! what a message says of itself (anyone can send mail with this header or that address).

use super::*;

/// The header a filed document's message carries: the source's slug, then `; id=` and the
/// item's id at the source when it has one.
pub const FILED_HEADER: &str = "X-MailCraft-Filed";

/// The domain of the address a filed document is from: never one mail goes to.
pub const FILED_DOMAIN: &str = "filed.mailcraft.invalid";

/// The longest slug a source has, and the longest id written in the header, in characters.
const SLUG_MOST: usize = 40;
const ID_MOST: usize = 120;

/// A document to file: the source it's from, by the name the person knows it by, the item's id
/// there (empty: none), its subject, a short text, the day it's of (Unix seconds), who it's
/// filed for (the account's own address, when it has one) and the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filed {
    pub source: String,
    pub id: String,
    pub subject: String,
    pub body: String,
    pub date: i64,
    pub to: Option<EmailAddress>,
    pub file: OutAttachment,
}

/// A source's slug, for its address and the header: its letters and digits in lower case, a
/// hyphen for each run of anything else (`PostScan Mail` is `postscan-mail`); `document` for a
/// name with neither.
pub fn filed_slug(source: &str) -> String {
    let mut slug = String::new();
    for c in source.trim().chars() {
        if slug.len() >= SLUG_MOST {
            break;
        }
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "document".to_string() } else { slug.to_string() }
}

/// The address a document filed from `source` is from: the source's name, on one line, over
/// its slug at [`FILED_DOMAIN`].
pub fn filed_address(source: &str) -> EmailAddress {
    let name: String = source.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    EmailAddress { name: name.split_whitespace().collect::<Vec<_>>().join(" "), email: format!("{}@{FILED_DOMAIN}", filed_slug(source)) }
}

/// Whether `email` is an address filed documents are from: no mailbox, so nothing is sent to it.
pub fn is_filed_address(email: &str) -> bool {
    email.trim().rsplit_once('@').is_some_and(|(_, domain)| domain.eq_ignore_ascii_case(FILED_DOMAIN))
}

/// What [`FILED_HEADER`] says of a document from `source` with `id` there: one line of ASCII.
fn filed_mark(source: &str, id: &str) -> String {
    let id: String = id.trim().chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(ID_MOST).collect();
    let id = id.trim();
    if id.is_empty() { filed_slug(source) } else { format!("{}; id={id}", filed_slug(source)) }
}

/// The message that carries `f`, with Message-ID `message_id`: from its source's address, dated
/// the item's day, its text, the file attached, and [`FILED_HEADER`] first.
pub fn filed_message(f: &Filed, message_id: &str) -> Result<Vec<u8>, String> {
    let draft = Draft {
        to: f.to.iter().cloned().collect(),
        subject: clean_subject(&f.subject),
        body: f.body.clone(),
        attachments: vec![f.file.clone()],
        ..Draft::default()
    };
    let built = build(&draft, &filed_address(&f.source), f.date, message_id)?;
    let mut raw = format!("{FILED_HEADER}: {}\r\n", filed_mark(&f.source, &f.id)).into_bytes();
    raw.extend(built);
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter() -> Filed {
        Filed {
            source: "PostScan Mail".into(),
            id: "197299".into(),
            subject: "American Express statement".into(),
            body: "Scanned 17 December.\n".into(),
            date: 1_797_500_000,
            to: Some(EmailAddress { name: String::new(), email: "me@studio.example".into() }),
            file: OutAttachment {
                name: "197299.pdf".into(),
                mime: "application/pdf".into(),
                data: b"%PDF-1.4 scan".to_vec(),
                content_id: String::new(),
            },
        }
    }

    /// The message reads back as what was filed: its source over an address that goes nowhere,
    /// its day, its text and its file, marked by the header, with no one to answer.
    #[test]
    fn a_filed_document_is_a_message_from_its_source_with_the_file() {
        let raw = filed_message(&letter(), "abc@filed.mailcraft.invalid").unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.starts_with("X-MailCraft-Filed: postscan-mail; id=197299\r\n"), "{text}");
        assert!(!text.to_ascii_lowercase().contains("\nreply-to:"), "no one to answer: {text}");
        let p = parse(&raw).unwrap();
        assert_eq!((p.from.name.as_str(), p.from.email.as_str()), ("PostScan Mail", "postscan-mail@filed.mailcraft.invalid"));
        assert!(is_filed_address(&p.from.email) && !is_filed_address("postscan@postscanmail.example"));
        assert_eq!((p.subject.as_str(), p.date, p.message_id.as_str()), ("American Express statement", 1_797_500_000, "abc@filed.mailcraft.invalid"));
        assert_eq!(p.to.first().map(|a| a.email.as_str()), Some("me@studio.example"));
        assert!(p.reply_to.is_empty() && p.text.contains("Scanned 17 December."));
        assert_eq!(p.attachments.len(), 1);
        let file = attachment_out(&raw, p.attachments[0].index).unwrap();
        assert_eq!((file.name.as_str(), file.mime.as_str(), file.data.as_slice()), ("197299.pdf", "application/pdf", &b"%PDF-1.4 scan"[..]));
    }

    /// A source's name or an item's id can't break the header's line or the address: the slug is
    /// letters, digits and hyphens, and the id one line of ASCII.
    #[test]
    fn a_source_and_an_id_from_anywhere_stay_one_header_line() {
        assert_eq!(filed_slug("  Büro – Scan/2  "), "b-ro-scan-2");
        assert_eq!(filed_slug("郵便"), "document");
        assert_eq!(filed_slug(&"a".repeat(500)).len(), SLUG_MOST);
        let f = Filed { source: "Evil\r\nBcc: x@y.example".into(), id: "1\r\nX-Other: 2\u{e9}".into(), ..letter() };
        let raw = filed_message(&f, "abc@filed.mailcraft.invalid").unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.starts_with("X-MailCraft-Filed: evil-bcc-x-y-example; id=1X-Other: 2\r\n"), "{text}");
        let p = parse(&raw).unwrap();
        assert!(p.bcc.is_empty() && is_filed_address(&p.from.email), "{:?}", p.from);
        assert!(filed_message(&Filed { id: String::new(), ..letter() }, "a@b").unwrap().starts_with(b"X-MailCraft-Filed: postscan-mail\r\n"));
    }

    proptest::proptest! {
        /// Whatever the source, the id and the subject say, the message reads back from the
        /// address filed documents are from, with its file whole and the header on one line.
        #[test]
        fn any_source_id_and_subject_build_a_message_that_reads_back(source in ".{0,60}", id in ".{0,60}", subject in ".{0,80}", data in proptest::collection::vec(proptest::num::u8::ANY, 1..300)) {
            let file = OutAttachment { name: "scan.pdf".into(), mime: "application/pdf".into(), data: data.clone(), content_id: String::new() };
            let f = Filed { source, id, subject, file, ..letter() };
            let raw = filed_message(&f, "abc@filed.mailcraft.invalid").unwrap();
            let line_end = raw.windows(2).position(|w| w == b"\r\n").unwrap();
            let mark = &raw[..line_end];
            proptest::prop_assert!(mark.starts_with(b"X-MailCraft-Filed: ") && mark.iter().all(|b| b.is_ascii_graphic() || *b == b' '));
            let p = parse(&raw).unwrap();
            proptest::prop_assert!(is_filed_address(&p.from.email) && p.reply_to.is_empty() && p.bcc.is_empty() && p.cc.is_empty());
            proptest::prop_assert_eq!(p.to.len(), 1);
            proptest::prop_assert_eq!(p.attachments.len(), 1);
            proptest::prop_assert_eq!(attachment_out(&raw, p.attachments[0].index).unwrap().data, data);
        }
    }

    /// Answering a filed document addresses no one: its sender has no mailbox.
    #[test]
    fn a_reply_to_a_filed_document_goes_to_no_one() {
        let raw = filed_message(&letter(), "abc@filed.mailcraft.invalid").unwrap();
        let p = parse(&raw).unwrap();
        let clock = mailcraft_model::dates::Clock::new(1_797_600_000, 0);
        for mode in [ReplyMode::Reply, ReplyMode::ReplyAll] {
            let d = reply(&p, mode, &["me@studio.example".to_string()], &clock, &QuoteWords::default(), "");
            assert!(d.to.is_empty() && d.cc.is_empty(), "{mode:?}: {:?} {:?}", d.to, d.cc);
            assert_eq!(d.subject, "Re: American Express statement");
        }
    }
}
