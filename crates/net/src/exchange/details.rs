//! A contact's details past the fields both transports always had (issue #324): the parts of
//! its name, its nickname, its profession, its web page, its IM addresses and its anniversary,
//! as Exchange keeps them. EWS and Graph name them apart; what they hold is the same.

use mailcraft_model::vcard::{Card, Typed};

/// The most characters a detail read from the server keeps (a name part, a web page, an IM
/// address): the answer is capped as a whole, and each detail too.
const MAX_DETAIL: usize = 2048;
/// The IM addresses Exchange keeps for a contact (EWS's `ImAddress1` to `ImAddress3`).
pub(crate) const IM_SLOTS: usize = 3;
/// The kind a contact's web page has: Exchange keeps one, its business home page.
const WEB_KIND: &str = "work";

/// A detail as the server gave it, trimmed and capped.
pub(crate) fn detail(v: &str) -> String {
    v.trim().chars().take(MAX_DETAIL).collect::<String>().trim_end().to_string()
}

/// A contact's details, as Exchange keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Details {
    pub middle: String,
    /// The title before the name (`Dr.`).
    pub prefix: String,
    /// What follows the name (`Jr.`): Exchange's generation.
    pub suffix: String,
    pub nickname: String,
    pub profession: String,
    /// Its web page: Exchange's business home page.
    pub web: String,
    pub ims: Vec<String>,
    /// `YYYY-MM-DD` (or `--MM-DD`), empty for none.
    pub anniversary: String,
}

impl Details {
    /// What a card sends: its first web page of the business kind (else its first), its first
    /// [`IM_SLOTS`] IM addresses.
    pub(crate) fn of(c: &Card) -> Details {
        let urls = c.urls();
        let web = urls.iter().find(|u| u.kind == WEB_KIND).or_else(|| urls.first()).map(|u| u.value.clone()).unwrap_or_default();
        Details {
            middle: c.middle(),
            prefix: c.prefix(),
            suffix: c.suffix(),
            nickname: c.nickname(),
            profession: c.role(),
            web,
            ims: c.ims().into_iter().map(|t| t.value).take(IM_SLOTS).collect(),
            anniversary: c.anniversary(),
        }
    }

    /// Put into a card read from the server, each capped (and the IM addresses at
    /// [`IM_SLOTS`]).
    pub(crate) fn put_in(self, c: &mut Card) {
        c.set_name_parts(&detail(&self.middle), &detail(&self.prefix), &detail(&self.suffix));
        c.set_nickname(&detail(&self.nickname));
        c.set_role(&detail(&self.profession));
        let web = detail(&self.web);
        if !web.is_empty() {
            c.set_urls(&[Typed { value: web, kind: WEB_KIND.into() }]);
        }
        let ims: Vec<Typed> =
            self.ims.iter().map(|v| detail(v)).filter(|v| !v.is_empty()).take(IM_SLOTS).map(|value| Typed { value, kind: String::new() }).collect();
        c.set_ims(&ims);
        c.set_anniversary(&self.anniversary);
    }
}

/// A contact with every detail Exchange keeps, made here: for both transports' round trips.
#[cfg(test)]
pub(crate) fn detailed_card(uid: &str) -> Card {
    let mut c = Card {
        uid: uid.into(),
        name: "Dr. Zoë Marie Park Jr.".into(),
        given: "Zoë".into(),
        family: "Park".into(),
        org: "Studio Lantern".into(),
        department: "Story".into(),
        title: "Director".into(),
        emails: vec![Typed { value: "zoe@studio.example".into(), kind: String::new() }],
        ..Default::default()
    };
    c.set_name_parts("Marie", "Dr.", "Jr.");
    c.set_nickname("Zo");
    c.set_role("Producer");
    c.set_urls(&[Typed { value: "https://studio.example/zoe".into(), kind: WEB_KIND.into() }]);
    c.set_ims(&[
        Typed { value: "xmpp:zoe@chat.example".into(), kind: String::new() },
        Typed { value: "sip:zoe@voip.example".into(), kind: String::new() },
    ]);
    c.set_anniversary("2010-06-05");
    c
}

/// The details of [`detailed_card`] (but its anniversary, which Graph hasn't), as a card read
/// back says them.
#[cfg(test)]
pub(crate) fn assert_details(back: &Card, anniversary: bool) {
    let sent = detailed_card("x");
    assert_eq!(
        (back.middle(), back.prefix(), back.suffix(), back.nickname(), back.role(), back.department.as_str()),
        ("Marie".into(), "Dr.".into(), "Jr.".into(), "Zo".into(), "Producer".into(), "Story"),
        "{back:?}"
    );
    assert_eq!(back.urls(), sent.urls());
    assert_eq!(back.ims(), sent.ims());
    assert_eq!(back.anniversary(), if anniversary { sent.anniversary() } else { String::new() });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a server sends is capped: a detail at its length, the IM addresses at three; a
    /// day that isn't one is none.
    #[test]
    fn details_read_from_a_server_are_capped() {
        let mut c = Card::default();
        Details {
            nickname: "z".repeat(1_000_000),
            ims: (0..1000).map(|i| format!("im{i}@chat.example")).collect(),
            anniversary: "soon".into(),
            web: "  ".into(),
            ..Default::default()
        }
        .put_in(&mut c);
        assert_eq!(c.nickname().chars().count(), MAX_DETAIL);
        assert_eq!(c.ims().len(), IM_SLOTS);
        assert_eq!((c.anniversary(), c.urls().len()), (String::new(), 0));
    }

    /// A card's business page goes first; three of its IM addresses go.
    #[test]
    fn a_card_sends_its_business_page_and_three_ims() {
        let mut c = detailed_card("x");
        c.set_urls(&[
            Typed { value: "https://home.example".into(), kind: "home".into() },
            Typed { value: "https://work.example".into(), kind: "work".into() },
        ]);
        let ims: Vec<Typed> = (0..5).map(|i| Typed { value: format!("im{i}@chat.example"), kind: String::new() }).collect();
        c.set_ims(&ims);
        let d = Details::of(&c);
        assert_eq!((d.web.as_str(), d.ims.len()), ("https://work.example", IM_SLOTS));
    }
}
