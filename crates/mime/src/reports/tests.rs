use super::*;
use mailcraft_model::{Flags, MessageKey, ReportKind};
use proptest::prelude::*;

/// A `multipart/report` of `report_type` from the reporting server, its parts as given (each
/// its header block and body).
fn report_message(report_type: &str, parts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = format!(
        "From: Mail Delivery System <mailer-daemon@mx.studio.example>\r\nTo: riley@studio.example\r\nSubject: Report\r\n\
         Message-ID: <report-1@mx.studio.example>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/report; report-type={report_type}; boundary=\"R\"\r\n\r\n"
    );
    for (head, body) in parts {
        out.push_str(&format!("--R\r\n{head}\r\n\r\n{body}\r\n"));
    }
    out.push_str("--R--\r\n");
    out.into_bytes()
}

const HUMAN: (&str, &str) = ("Content-Type: text/plain; charset=us-ascii", "Your message couldn't be delivered.");

fn delivery(report: Option<Report>) -> DeliveryReport {
    match report {
        Some(Report::Delivery(d)) => d,
        other => panic!("not a delivery report: {other:?}"),
    }
}

fn disposition_of(report: Option<Report>) -> DispositionReport {
    match report {
        Some(Report::Disposition(d)) => d,
        other => panic!("not a disposition report: {other:?}"),
    }
}

/// A bounce as Postfix writes one: the envelope id MailCraft gave, the server, and for the
/// recipient its address, what happened, the status and the server's words (folded); the
/// reported message's Message-ID from the header it returned.
#[test]
fn a_bounce_says_what_failed_for_whom_and_why() {
    let status = "Reporting-MTA: dns; mx.studio.example\r\nX-Postfix-Queue-ID: 4C1\r\nOriginal-Envelope-Id: mc.l0a1b2c3d4e.1\r\n\
                  Arrival-Date: Wed, 16 Dec 2026 10:00:00 +0000\r\n\r\n\
                  Final-Recipient: rfc822; gone@example.org\r\nOriginal-Recipient: rfc822;Gone@example.org\r\nAction: failed\r\n\
                  Status: 5.1.1\r\nRemote-MTA: dns; mx.example.org\r\nDiagnostic-Code: smtp; 550 5.1.1 <gone@example.org>:\r\n    \
                  Recipient address rejected: User unknown";
    let raw = report_message(
        "delivery-status",
        &[
            HUMAN,
            ("Content-Type: message/delivery-status", status),
            ("Content-Type: text/rfc822-headers", "From: riley@studio.example\r\nMessage-ID: <plan-7@studio.example>\r\nSubject: Plan"),
        ],
    );
    let d = delivery(report_of(&raw));
    assert_eq!(d.envelope_id, "mc.l0a1b2c3d4e.1");
    assert_eq!(d.reporting_mta, "mx.studio.example");
    assert_eq!(d.original_message_id, "plan-7@studio.example");
    assert_eq!(
        d.recipients,
        [RecipientStatus {
            original: "Gone@example.org".into(),
            recipient: "gone@example.org".into(),
            action: DeliveryAction::Failed,
            status: "5.1.1".into(),
            diagnostic: "550 5.1.1 <gone@example.org>: Recipient address rejected: User unknown".into(),
        }]
    );
}

/// A delivery receipt for two recipients, its status sent as base64, the whole message
/// returned: each recipient's action, and the message's id from the message itself.
#[test]
fn a_delivery_receipt_for_each_recipient() {
    let status = "Reporting-MTA: dns;mx.studio.example\r\nOriginal-Envelope-Id: mc+2Bx\r\n\r\n\
                  Final-Recipient: rfc822;ana@example.org\r\nAction: delivered (to mailbox)\r\nStatus: 2.0.0\r\n\r\n\
                  Final-Recipient: rfc822;<lee@example.org>\r\nAction: relayed\r\nStatus: 2.0.0 (sent on)\r\n";
    let encoded = mailcraft_model::base64::encode(status.as_bytes());
    let raw = report_message(
        "\"delivery-status\"",
        &[
            HUMAN,
            ("Content-Type: message/delivery-status\r\nContent-Transfer-Encoding: base64", &encoded),
            ("Content-Type: message/rfc822", "From: riley@studio.example\r\nMessage-ID: <plan-8@studio.example>\r\n\r\nHello"),
        ],
    );
    let d = delivery(report_of(&raw));
    assert_eq!(d.envelope_id, "mc+x", "its xtext undone");
    assert_eq!(d.original_message_id, "plan-8@studio.example");
    let said: Vec<(&str, DeliveryAction, &str)> = d.recipients.iter().map(|r| (r.recipient.as_str(), r.action, r.status.as_str())).collect();
    assert_eq!(said, [("ana@example.org", DeliveryAction::Delivered, "2.0.0"), ("lee@example.org", DeliveryAction::Relayed, "2.0.0")]);
}

/// RFC 6533's report for an address outside ASCII: its `utf-8` address's escapes undone, its
/// returned header read from `message/global-headers`.
#[test]
fn a_report_for_an_address_outside_ascii() {
    let status = "Reporting-MTA: dns; mx.studio.example\r\n\r\nFinal-Recipient: utf-8; j\\x{FC}rgen@example.org\r\n\
                  Original-Recipient: utf-8; jürgen@example.org\r\nAction: delayed\r\nStatus: 4.4.1\r\n";
    let raw = report_message(
        "global-delivery-status",
        &[
            HUMAN,
            ("Content-Type: message/global-delivery-status", status),
            ("Content-Type: message/global-headers", "Message-ID: <grüße@studio.example>"),
        ],
    );
    let d = delivery(report_of(&raw));
    assert_eq!(d.original_message_id, "grüße@studio.example");
    assert_eq!((d.recipients[0].recipient.as_str(), d.recipients[0].original.as_str()), ("jürgen@example.org", "jürgen@example.org"));
    assert_eq!(d.recipients[0].action, DeliveryAction::Delayed);
}

/// A read receipt: the message it's about, who read it and how; an automatic deletion; RFC
/// 2298's modifier passed over; with no Original-Message-ID, the returned header's.
#[test]
fn read_receipts_say_what_was_done_with_the_message() {
    let mdn = |fields: &str, returned: Option<&str>| {
        let mut parts = vec![HUMAN, ("Content-Type: message/disposition-notification", fields)];
        if let Some(head) = returned {
            parts.push(("Content-Type: text/rfc822-headers", head));
        }
        disposition_of(report_of(&report_message("disposition-notification", &parts)))
    };
    let read = mdn(
        "Reporting-UA: mail.example.org; Mail\r\nOriginal-Recipient: rfc822;ana@example.org\r\nFinal-Recipient: rfc822;ana@example.org\r\n\
         Original-Message-ID: <plan-9@studio.example>\r\nDisposition: manual-action/MDN-sent-manually; displayed",
        None,
    );
    assert_eq!(
        read,
        DispositionReport {
            original_message_id: "plan-9@studio.example".into(),
            recipient: "ana@example.org".into(),
            original: "ana@example.org".into(),
            disposition: Disposition::Displayed,
            automatic: false,
            sent_automatically: false,
        }
    );
    let deleted = mdn("Final-Recipient: rfc822;lee@example.org\r\nDisposition: automatic-action/MDN-sent-automatically; deleted", None);
    assert_eq!((deleted.disposition, deleted.automatic, deleted.sent_automatically), (Disposition::Deleted, true, true));
    let old = mdn("Disposition: manual-action/MDN-sent-manually; displayed/error", Some("Message-ID: <plan-10@studio.example>"));
    assert_eq!((old.disposition, old.original_message_id.as_str()), (Disposition::Displayed, "plan-10@studio.example"));
    for (said, kind) in [("dispatched", Disposition::Dispatched), ("processed", Disposition::Processed), ("failed", Disposition::Other)] {
        assert_eq!(mdn(&format!("Disposition: automatic-action/MDN-sent-automatically; {said}"), None).disposition, kind);
    }
}

/// Only a `multipart/report` with a status part is one: in the message itself or a
/// `multipart/mixed` around it, never in a message attached to another.
#[test]
fn what_is_and_isnt_a_report() {
    assert_eq!(report_of(b"From: a@b.example\r\nSubject: hi\r\n\r\nNot a report.\r\n"), None);
    assert_eq!(report_of(&report_message("delivery-status", &[HUMAN])), None, "no status part");
    assert_eq!(report_of(b""), None);
    let status = "Reporting-MTA: dns; mx.studio.example\r\n\r\nFinal-Recipient: rfc822; ana@example.org\r\nAction: failed\r\n";
    let inner = String::from_utf8(report_message("delivery-status", &[HUMAN, ("Content-Type: message/delivery-status", status)])).unwrap();
    let (head, body) = inner.split_once("\r\n\r\n").unwrap();
    let content_type = head.lines().find(|l| l.starts_with("Content-Type")).unwrap();
    let wrapped = format!(
        "From: a@b.example\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"W\"\r\n\r\n--W\r\n{content_type}\r\n\r\n{body}\r\n--W--\r\n"
    );
    assert_eq!(delivery(report_of(wrapped.as_bytes())).recipients[0].action, DeliveryAction::Failed);
    let forwarded = format!(
        "From: a@b.example\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"F\"\r\n\r\n--F\r\nContent-Type: text/plain\r\n\r\nSee below.\r\n\
         --F\r\nContent-Type: message/rfc822\r\n\r\n{inner}\r\n--F--\r\n"
    );
    assert_eq!(report_of(forwarded.as_bytes()), None, "a bounce forwarded isn't one");
}

/// Hostile input: no more recipients than [`RECIPIENTS_MAX`], no field longer than
/// [`FIELD_MAX`], however long it's written or folded.
#[test]
fn a_reports_recipients_and_fields_are_capped() {
    let mut status = String::from("Reporting-MTA: dns; mx.studio.example\r\n");
    for i in 0..500 {
        status.push_str(&format!("\r\nFinal-Recipient: rfc822; r{i}@example.org\r\nAction: failed\r\n"));
    }
    let raw = report_message("delivery-status", &[("Content-Type: message/delivery-status", &status)]);
    let d = delivery(report_of(&raw));
    assert_eq!(d.recipients.len(), RECIPIENTS_MAX);
    assert_eq!(d.recipients[99].recipient, "r99@example.org");
    let long = "x".repeat(5000);
    let folded = format!("Final-Recipient: rfc822; {long}\r\nAction: failed\r\nDiagnostic-Code: smtp; a\r\n{}", format!(" {long}\r\n").repeat(10));
    let raw = report_message("delivery-status", &[("Content-Type: message/delivery-status", &folded)]);
    let r = &delivery(report_of(&raw)).recipients[0];
    assert_eq!(r.recipient.chars().count(), FIELD_MAX - "rfc822; ".len());
    assert!(r.diagnostic.chars().count() <= FIELD_MAX, "{}", r.diagnostic.len());
}

/// A field's comments (RFC 3464 §2.1.1: text in parentheses) aren't part of the address or the
/// server it names, nested or escaped; a quoted local part keeps its own.
#[test]
fn comments_are_not_part_of_an_address() {
    let status = "Reporting-MTA: dns; mx.studio.example (Postfix)\r\n\r\n\
                  Final-Recipient: rfc822; ana@example.org (Ana (sales) \\) Lima)\r\n\
                  Original-Recipient: (as sent) rfc822;ana@example.org\r\nAction: failed\r\n\r\n\
                  Final-Recipient: rfc822; \"lee (work)\"@example.org\r\nAction: delivered\r\n";
    let raw = report_message("delivery-status", &[HUMAN, ("Content-Type: message/delivery-status", status)]);
    let d = delivery(report_of(&raw));
    assert_eq!(d.reporting_mta, "mx.studio.example");
    assert_eq!((d.recipients[0].recipient.as_str(), d.recipients[0].original.as_str()), ("ana@example.org", "ana@example.org"));
    assert_eq!(d.recipients[1].recipient, "\"lee (work)\"@example.org");
    let mdn = report_message(
        "disposition-notification",
        &[
            HUMAN,
            (
                "Content-Type: message/disposition-notification",
                "Final-Recipient: rfc822;ana@example.org (Ana)\r\nDisposition: manual-action/MDN-sent-manually; displayed",
            ),
        ],
    );
    assert_eq!(disposition_of(report_of(&mdn)).recipient, "ana@example.org");
}

#[test]
fn xtext_status_codes_and_escapes() {
    assert_eq!(xtext_decode("mc.l1.2"), "mc.l1.2");
    assert_eq!(xtext_decode("a+2Bb+3Dc"), "a+b=c");
    assert_eq!(xtext_decode("a+2"), "a+2", "too short");
    assert_eq!(xtext_decode("a+ZZ+"), "a+ZZ+");
    assert_eq!(xtext_decode("+C3+A9"), "é");
    assert_eq!(xtext_decode("+FF"), "\u{FFFD}");
    for (said, code) in [("5.1.1", "5.1.1"), ("4.4.7 (delayed)", "4.4.7"), ("2.0.0", "2.0.0"), ("5.123.100", "5.123.100")] {
        assert_eq!(status_code(said), code);
    }
    for bad in ["", "3.1.1", "5.1", "5.1.1.1", "5.1234.1", "5.a.1", "550"] {
        assert_eq!(status_code(bad), "", "{bad}");
    }
    assert_eq!(unescape_utf8("a\\x{E9}b\\x{1F600}"), "aéb😀");
    assert_eq!(unescape_utf8("a\\x{}\\x{D800}\\x{1234567}\\x{E9"), "a\\x{}\\x{D800}\\x{1234567}\\x{E9");
}

/// The list's entry says a message is a report, and which kind, from its header alone.
#[test]
fn a_summary_says_whether_its_a_report() {
    let summary = |head: &str| crate::summary_from_header(head.as_bytes(), MessageKey::default(), Flags::default(), 0, 0).report;
    let head = |ct: &str| format!("From: a@b.example\r\nSubject: s\r\nContent-Type: {ct}\r\n\r\n");
    assert_eq!(summary(&head("multipart/report; report-type=delivery-status; boundary=x")), ReportKind::Delivery);
    assert_eq!(summary(&head("Multipart/Report; boundary=x; report-type=\"global-delivery-status\"")), ReportKind::Delivery);
    assert_eq!(summary(&head("multipart/report; report-type=disposition-notification; boundary=x")), ReportKind::Disposition);
    assert_eq!(summary(&head("multipart/report; report-type=feedback-report; boundary=x")), ReportKind::Other);
    assert_eq!(summary(&head("multipart/report; boundary=x")), ReportKind::Other);
    assert_eq!(summary(&head("multipart/mixed; report-type=delivery-status; boundary=x")), ReportKind::None);
    assert_eq!(summary(&head("text/plain")), ReportKind::None);
}

/// A recipient as the round trip writes and reads it.
fn recipient() -> impl Strategy<Value = RecipientStatus> {
    let action = prop_oneof![
        Just(DeliveryAction::Failed),
        Just(DeliveryAction::Delayed),
        Just(DeliveryAction::Delivered),
        Just(DeliveryAction::Relayed),
        Just(DeliveryAction::Expanded),
    ];
    ("[a-z0-9.]{1,20}@[a-z]{1,10}\\.example", action, "[245]\\.[0-9]{1,3}\\.[0-9]{1,3}", "[ -~]{0,80}").prop_map(|(addr, action, status, said)| {
        RecipientStatus { original: addr.clone(), recipient: addr, action, status, diagnostic: said.trim().to_string() }
    })
}

/// How a report says an action.
fn said(action: DeliveryAction) -> &'static str {
    match action {
        DeliveryAction::Failed => "failed",
        DeliveryAction::Delayed => "delayed",
        DeliveryAction::Delivered => "delivered",
        DeliveryAction::Relayed => "relayed",
        DeliveryAction::Expanded => "expanded",
        DeliveryAction::Unknown => "unknown",
    }
}

proptest! {
    /// What a delivery report says comes back as it was written, for any recipients.
    #[test]
    fn a_delivery_report_reads_back_as_written(envid in "[!-*,-<>-~]{1,40}", recipients in prop::collection::vec(recipient(), 1..8)) {
        let mut status = format!("Reporting-MTA: dns; mx.studio.example\r\nOriginal-Envelope-Id: {envid}\r\n");
        for r in &recipients {
            status.push_str(&format!(
                "\r\nOriginal-Recipient: rfc822;{}\r\nFinal-Recipient: rfc822; {}\r\nAction: {}\r\nStatus: {}\r\nDiagnostic-Code: smtp; {}\r\n",
                r.original, r.recipient, said(r.action), r.status, r.diagnostic
            ));
        }
        let raw = report_message("delivery-status", &[HUMAN, ("Content-Type: message/delivery-status", &status)]);
        let d = delivery(report_of(&raw));
        prop_assert_eq!(d.envelope_id, envid);
        prop_assert_eq!(d.recipients, recipients);
    }

    /// Any bytes, as a whole message or as a report's status part, read without a panic and
    /// within the caps.
    #[test]
    fn any_report_reads_within_its_caps(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let text = String::from_utf8_lossy(&bytes);
        for raw in [bytes.clone(), report_message("delivery-status", &[("Content-Type: message/delivery-status", &text)])] {
            match report_of(&raw) {
                Some(Report::Delivery(d)) => {
                    prop_assert!(d.recipients.len() <= RECIPIENTS_MAX);
                    for f in d.recipients.iter().flat_map(|r| [&r.original, &r.recipient, &r.diagnostic]) {
                        prop_assert!(f.chars().count() <= FIELD_MAX);
                    }
                }
                Some(Report::Disposition(d)) => prop_assert!(d.recipient.chars().count() <= FIELD_MAX),
                None => {}
            }
        }
    }
}
