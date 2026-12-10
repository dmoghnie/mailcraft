//! A task list renamed or deleted on the server (gap 14): a collection's `displayname` changed
//! (`PROPPATCH`, RFC 4918 §9.2), or the collection deleted with what it holds (`DELETE`, §9.6.1).
//! Which collections may be is the sync's to say ([`super::syncing`]).

use super::*;

impl Dav {
    /// Call the collection at `url` `name`: the HTTP status when the server didn't (`Err`
    /// inside), the request's or its property's (a `207` whose `displayname` was refused).
    pub fn rename_collection(&self, url: &str, name: &str) -> Result<std::result::Result<(), u16>> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propertyupdate xmlns:d=\"DAV:\"><d:set><d:prop><d:displayname>{}</d:displayname></d:prop></d:set></d:propertyupdate>",
            crate::xml::esc(name)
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

    /// Delete the collection at `url` with everything in it: the HTTP status when the server
    /// didn't (`Err` inside). One already gone is deleted.
    pub fn remove_collection(&self, url: &str) -> Result<std::result::Result<(), u16>> {
        let req = Request { method: "DELETE".into(), url: url.into(), max: 1 << 20, ..Default::default() };
        let resp = self.send(&req)?;
        if let Some(why) = self.token_refused(&resp) {
            return Err(NetError::Auth(why));
        }
        match resp.status {
            200..=299 | 404 | 410 => Ok(Ok(())),
            401 => Err(NetError::Auth("the calendar server refused the user name or password".into())),
            // A 207 names what in it wasn't deleted: the collection is still there.
            s => Ok(Err(s)),
        }
    }
}

/// The first status of a `PROPPATCH`'s multistatus answer that isn't a success (`HTTP/1.1 403
/// Forbidden` → 403), if any; one that doesn't read is 500.
pub fn proppatch_refused(xml: &str) -> Option<u16> {
    let doc = crate::xml::parse(xml);
    let mut statuses = Vec::new();
    doc.all("status", &mut statuses);
    statuses.iter().map(|s| s.text.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(500)).find(|c| !(200..300).contains(c))
}

#[cfg(test)]
mod tests {
    use super::proppatch_refused;

    #[test]
    fn a_refused_property_is_found() {
        let ok = "<d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>/x/</d:href><d:propstat><d:prop><d:displayname/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>";
        assert_eq!(proppatch_refused(ok), None);
        assert_eq!(proppatch_refused(&ok.replace("200 OK", "403 Forbidden")), Some(403));
        assert_eq!(proppatch_refused(&ok.replace("HTTP/1.1 200 OK", "junk")), Some(500));
        assert_eq!(proppatch_refused("<not xml"), None);
    }
}
