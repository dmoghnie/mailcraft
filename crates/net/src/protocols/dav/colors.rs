//! A calendar's colour written to the server (gap 27): Apple's `calendar-color` property
//! (`http://apple.com/ns/ical/`), which Nextcloud, SOGo, Radicale and Apple's Calendar keep and
//! show, set with a `PROPPATCH` (RFC 4918 §9.2). Which calendars may be is the sync's to say
//! ([`super::syncing`]).

use super::*;

impl Dav {
    /// Give the calendar at `url` the colour `hex` (`#RRGGBB`): the HTTP status when the server
    /// didn't (`Err` inside), the request's or its property's (a `207` whose `calendar-color`
    /// was refused).
    pub fn set_calendar_color(&self, url: &str, hex: &str) -> Result<std::result::Result<(), u16>> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propertyupdate xmlns:d=\"DAV:\" xmlns:a=\"http://apple.com/ns/ical/\"><d:set><d:prop><a:calendar-color>{}</a:calendar-color></d:prop></d:set></d:propertyupdate>",
            crate::xml::esc(hex)
        );
        let req = Request {
            method: "PROPPATCH".into(),
            url: url.into(),
            headers: vec![("Content-Type".into(), "application/xml; charset=utf-8".into())],
            body: body.into_bytes(),
            max: 1 << 20,
        };
        let resp = self.send(&req)?;
        if let Some(why) = self.token_refused(&resp) {
            return Err(NetError::Auth(why));
        }
        match resp.status {
            207 => Ok(proppatch_refused(&String::from_utf8_lossy(&resp.body)).map_or(Ok(()), Err)),
            200..=299 => Ok(Ok(())),
            401 => Err(NetError::Auth("the calendar server refused the user name or password".into())),
            s => Ok(Err(s)),
        }
    }
}
