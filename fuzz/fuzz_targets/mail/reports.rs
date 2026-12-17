//! A report about a message MailCraft sent, as a server or a mail app sends it back: a
//! delivery status notification (a bounce or a delivery receipt) or a read receipt, read for
//! what it says of the message and each recipient. The input is the whole message, and again
//! as the status part of a report built around it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_mime::reports::{self, FIELD_MAX, RECIPIENTS_MAX, Report};

/// A report whose status part (of `kind`) is `status`.
fn around(kind: &str, status: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "From: mailer-daemon@mx.studio.example\r\nMIME-Version: 1.0\r\nContent-Type: multipart/report; report-type=x; boundary=\"R\"\r\n\r\n\
         --R\r\nContent-Type: text/plain\r\n\r\nReport.\r\n--R\r\nContent-Type: {kind}\r\n\r\n"
    )
    .into_bytes();
    raw.extend_from_slice(status);
    raw.extend_from_slice(b"\r\n--R--\r\n");
    raw
}

fn check(report: Option<Report>) {
    match report {
        Some(Report::Delivery(d)) => {
            assert!(d.recipients.len() <= RECIPIENTS_MAX);
            for r in &d.recipients {
                assert!(r.recipient.chars().count() <= FIELD_MAX && r.diagnostic.chars().count() <= FIELD_MAX);
            }
        }
        Some(Report::Disposition(d)) => assert!(d.recipient.chars().count() <= FIELD_MAX),
        None => {}
    }
}

fuzz_target!(|data: &[u8]| {
    check(reports::report_of(data));
    check(reports::report_of(&around("message/delivery-status", data)));
    check(reports::report_of(&around("message/disposition-notification", data)));
    let _ = reports::xtext_decode(&String::from_utf8_lossy(data));
});
