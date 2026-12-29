//! What the meeting mail MailCraft writes says, in the window's language (issue #235: invitations,
//! updates, cancellations, answers and forwards went in English, dates too): the engine's
//! templates, translated here, with the online meeting's block and the default categories.

use mailcraft_engine::MailWords;

/// The words for the current language.
pub fn mail_words() -> MailWords {
    MailWords {
        invitation: tl!("Invitation: {summary}").into(),
        updated: tl!("Updated: {summary}").into(),
        cancelled: tl!("Cancelled: {summary}").into(),
        cancelled_on: tl!("Cancelled: {summary} ({when})").into(),
        cancelled_body: tl!("{summary} has been cancelled.").into(),
        cancelled_on_body: tl!("{summary} on {when} has been cancelled.").into(),
        when: tl!("When: {when}").into(),
        place: tl!("Where: {place}").into(),
        forward: tl!("Fwd: {summary}").into(),
        forwarded_body: tl!("{who} forwarded you this meeting, organized by {organizer}.").into(),
        delegated_body: tl!("{who} asked you to go to this meeting in their place. It's organized by {organizer}.").into(),
        accepted: tl!("Accepted: {summary}").into(),
        tentative: tl!("Tentative: {summary}").into(),
        declined: tl!("Declined: {summary}").into(),
        delegated: tl!("Delegated: {summary}").into(),
        accepted_body: tl!("{who} accepted the invitation to {summary}.").into(),
        tentative_body: tl!("{who} tentatively accepted the invitation to {summary}.").into(),
        declined_body: tl!("{who} declined the invitation to {summary}.").into(),
        delegated_answer_body: tl!("{who} asked {delegate} to go to {summary} in their place.").into(),
        proposed: tl!("New time proposed: {summary}").into(),
        proposed_body: tl!("{who} proposes a new time for {summary}: {when}.").into(),
        proposed_occurrence_body: tl!("{who} proposes a new time for {summary} on {occurrence}: {when}.").into(),
        proposal_declined: tl!("New time declined: {summary}").into(),
        proposal_declined_body: tl!("The proposed new time for {summary} was declined. The meeting stays as it was.").into(),
        filed_body: tl!("Filed by MailCraft's AI from {source}. Nobody sent this message, so it can't be answered.").into(),
        meeting: crate::pim_dialogs::meeting_labels(),
        date: super::date,
        categories: [tl!("Important"), tl!("Work"), tl!("Personal"), tl!("To do"), tl!("Later")].map(String::from),
        print: mailcraft_engine::PrintWords {
            from: tl!("From").into(),
            to: tl!("To").into(),
            cc: tl!("Cc").into(),
            date: tl!("Date").into(),
            attachments: tl!("Attachments").into(),
            not_loaded: tl!("Pictures from the web weren't loaded.").into(),
            cut: tl!("(The rest of the message didn't fit in this document.)").into(),
            rtl: crate::i18n::current().rtl(),
            // A printed event's, contact's or task's words (issue #329): each of the engine's
            // `PRINT_WORDS`, which the catalogs' test counts in.
            word: |english| crate::i18n::t(english).to_string(),
        },
        // Over the original a reply or forward quotes, as Outlook writes it in the user's language.
        quote: mailcraft_engine::mime::QuoteWords {
            from: tl!("From:").into(),
            sent: tl!("Sent:").into(),
            to: tl!("To:").into(),
            cc: tl!("Cc:").into(),
            subject: tl!("Subject:").into(),
            date: super::date,
            // In place of those four, when that's chosen (issue #575).
            wrote: tl!("On {date}, {name} wrote:").into(),
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, set_current};

    /// Every template keeps the names it's filled with, in every language (a translation that
    /// lost `{summary}` would send a subject without the meeting's name).
    #[test]
    fn every_language_keeps_the_names_filled_in() {
        let english = MailWords::default();
        // Every field named (no `..`): a template added to `MailWords` fails to build here until
        // it's checked too, or said to be no template.
        let pairs = |w: &MailWords| {
            let MailWords {
                invitation,
                updated,
                cancelled,
                cancelled_on,
                cancelled_body,
                cancelled_on_body,
                when,
                place,
                forward,
                forwarded_body,
                delegated_body,
                accepted,
                tentative,
                declined,
                delegated,
                accepted_body,
                tentative_body,
                declined_body,
                delegated_answer_body,
                proposed,
                proposed_body,
                proposed_occurrence_body,
                proposal_declined,
                proposal_declined_body,
                filed_body,
                meeting: _,
                date: _,
                categories: _,
                print: _,
                quote: _,
            } = w;
            vec![
                invitation.clone(),
                updated.clone(),
                cancelled.clone(),
                cancelled_on.clone(),
                cancelled_body.clone(),
                cancelled_on_body.clone(),
                when.clone(),
                place.clone(),
                forward.clone(),
                forwarded_body.clone(),
                delegated_body.clone(),
                accepted.clone(),
                tentative.clone(),
                declined.clone(),
                delegated.clone(),
                accepted_body.clone(),
                tentative_body.clone(),
                declined_body.clone(),
                delegated_answer_body.clone(),
                proposed.clone(),
                proposed_body.clone(),
                proposed_occurrence_body.clone(),
                proposal_declined.clone(),
                proposal_declined_body.clone(),
                filed_body.clone(),
            ]
        };
        let names = |s: &str| {
            let mut n: Vec<String> = s.split('{').skip(1).filter_map(|x| x.split_once('}').map(|(a, _)| a.to_string())).collect();
            n.sort();
            n
        };
        set_current(Lang::EN);
        let en = mail_words();
        assert_eq!(pairs(&en), pairs(&english), "English as the engine's own");
        for lang in Lang::for_picker() {
            set_current(lang);
            let w = mail_words();
            for (theirs, ours) in pairs(&w).iter().zip(pairs(&english)) {
                assert_eq!(names(theirs), names(&ours), "{}: {theirs}", lang.code());
            }
        }
        set_current(Lang::EN);
    }

    /// The header over a quoted original, in every language, is one that what reads a quote
    /// back knows (the line over it in a draft opened again, its labels bold, where someone's
    /// signature ends): each label the field it names, whole, on one line.
    #[test]
    fn every_languages_quote_labels_are_read_back() {
        use mailcraft_engine::model::messages::quoted::{Field, label};
        for lang in std::iter::once(Lang::EN).chain(Lang::for_picker()) {
            set_current(lang);
            let q = mail_words().quote;
            for (text, field) in
                [(&q.from, Field::From), (&q.sent, Field::Sent), (&q.to, Field::To), (&q.cc, Field::Cc), (&q.subject, Field::Subject)]
            {
                assert_eq!(label(&format!("{text} x")), Some((field, text.len())), "{}: {text}", lang.code());
                assert!(!text.contains('\n'), "{}: {text}", lang.code());
            }
            // The one line in their place is told from what's written.
            let line = q.wrote.replace("{date}", &(q.date)("Wed 14.10.2026 12:00")).replace("{name}", "Zoe Park");
            assert!(!line.contains('{') && line.contains("Zoe Park"), "{}: {line}", lang.code());
            assert!(mailcraft_engine::model::messages::quoted::says_wrote(&line), "{}: {line}", lang.code());
        }
        set_current(Lang::from_code("de").expect("German"));
        let de = mail_words().quote;
        assert_eq!([de.from, de.sent, de.subject], ["Von:", "Gesendet:", "Betreff:"]);
        assert!((de.date)("Wed 14.10.2026 12:00").starts_with("Mi"), "the day as German names it");
        set_current(Lang::EN);
    }
}
