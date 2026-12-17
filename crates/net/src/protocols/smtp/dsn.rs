//! Delivery status notifications asked for as a message is handed over (RFC 3461): `RET` and
//! `ENVID` on `MAIL FROM`, `NOTIFY` and `ORCPT` on each `RCPT TO`. Only to a server that offers
//! `DSN` in its `EHLO`: one that doesn't would refuse the parameters, and the message with them.

use mailcraft_model::DsnAsk;

/// The longest `ENVID`, as xtext (RFC 3461 §4.4): a longer one isn't given.
const ENVID_MAX: usize = 100;
/// The longest `ORCPT` value, its type and xtext (RFC 3461 §4.2): a longer one isn't given.
const ORCPT_MAX: usize = 500;

/// `text` as RFC 3461's xtext (§4): each byte from `!` to `~` as it is, but `+` and `=`, and
/// every other byte (a space, a control, UTF-8's) as `+` and two capital hex digits.
pub(super) fn xtext(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if (b'!'..=b'~').contains(&b) && b != b'+' && b != b'=' {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("+{b:02X}"));
        }
    }
    out
}

/// What `MAIL FROM` adds when reports are asked for: ` RET=HDRS` when only the header is to come
/// back, and ` ENVID=…` when there's one that fits.
pub(super) fn mail_params(ask: &DsnAsk) -> String {
    let mut out = String::new();
    if ask.ret_headers {
        out.push_str(" RET=HDRS");
    }
    let envid = xtext(&ask.envid);
    if !envid.is_empty() && envid.len() <= ENVID_MAX {
        out.push_str(" ENVID=");
        out.push_str(&envid);
    }
    out
}

/// What `RCPT TO:<to>` adds when reports are asked for: when they're sent (`NOTIFY`), and the
/// address as it was given (`ORCPT`), for the report to name. An address outside ASCII goes
/// without `ORCPT` (RFC 6533's form for it is the server's to write).
pub(super) fn rcpt_params(ask: &DsnAsk, to: &str) -> String {
    let mut out = String::from(if ask.success { " NOTIFY=SUCCESS,FAILURE,DELAY" } else { " NOTIFY=FAILURE,DELAY" });
    let original = format!("rfc822;{}", xtext(to));
    if to.is_ascii() && original.len() <= ORCPT_MAX {
        out.push_str(" ORCPT=");
        out.push_str(&original);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn xtext_keeps_what_it_may_and_writes_the_rest_in_hex() {
        assert_eq!(xtext("mc.l0a1b2c3d4e.1"), "mc.l0a1b2c3d4e.1");
        assert_eq!(xtext("a+b=c d"), "a+2Bb+3Dc+20d");
        assert_eq!(xtext("é\r\n"), "+C3+A9+0D+0A");
        assert_eq!(xtext(""), "");
    }

    #[test]
    fn the_parameters_follow_what_was_asked() {
        let ask = DsnAsk { envid: "mc.l1.2".into(), success: true, ret_headers: true };
        assert_eq!(mail_params(&ask), " RET=HDRS ENVID=mc.l1.2");
        assert_eq!(rcpt_params(&ask, "ana+news@example.org"), " NOTIFY=SUCCESS,FAILURE,DELAY ORCPT=rfc822;ana+2Bnews@example.org");
        let failures = DsnAsk::default();
        assert_eq!(mail_params(&failures), "", "no ENVID, the return left to the server");
        assert_eq!(rcpt_params(&failures, "ana@example.org"), " NOTIFY=FAILURE,DELAY ORCPT=rfc822;ana@example.org");
        // Too long, or outside ASCII: left out, not cut.
        assert_eq!(mail_params(&DsnAsk { envid: "x".repeat(101), ..DsnAsk::default() }), "");
        assert_eq!(mail_params(&DsnAsk { envid: "+".repeat(34), ..DsnAsk::default() }), "", "102 as xtext");
        assert_eq!(rcpt_params(&failures, "jürgen@example.org"), " NOTIFY=FAILURE,DELAY");
        assert_eq!(rcpt_params(&failures, &format!("{}@example.org", "a".repeat(490))), " NOTIFY=FAILURE,DELAY");
    }

    proptest! {
        /// Anything comes back from its xtext as it was, as a report reads it (`mime::reports`),
        /// and the xtext holds nothing a command can't carry.
        #[test]
        fn xtext_reads_back(text in "\\PC{0,40}") {
            let x = xtext(&text);
            prop_assert!(x.bytes().all(|b| (b'!'..=b'~').contains(&b) && b != b'='));
            prop_assert_eq!(mailcraft_mime::reports::xtext_decode(&x), text);
        }
    }
}
