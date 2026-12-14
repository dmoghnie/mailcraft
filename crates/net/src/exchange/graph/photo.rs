//! People's photos on Exchange Online (gap 12), as on-premises Exchange's `GetUserPhoto` gives
//! them ([`crate::ews`]): a colleague's (`/users/{address}/photo`), the account's own
//! (`/me/photo`), and a contact's in the account's own contacts (`/me/contacts/{id}/photo`,
//! read and written). Microsoft's `profilePhoto` reference: a fixed size is asked for first
//! (`/photos/96x96/$value`), the one photo there is (`/photo/$value`) where that size isn't
//! offered; none is HTTP 404. What comes back is taken only as large as
//! [`crate::ews::MAX_PHOTO`], and only when it says it's a picture.

use super::*;

/// The size asked for first: as on-premises Exchange's (`HR96x96`), drawn at most 72 points.
const SIZED: &str = "photos/96x96/$value";
/// The photo there is, at whatever size, where the sized one isn't offered.
const ANY_SIZE: &str = "photo/$value";

/// The photo the organisation has for `who` (`None`: the account's own), asked of the Graph at
/// `base` with `token`. `None` when there's none, or when the token isn't allowed to read
/// people's photos (`User.ReadBasic.All`, or `User.Read` for one's own): refused, not failed.
pub fn user_photo(base: &str, token: &str, who: Option<&str>) -> Result<Option<Vec<u8>>> {
    let base = base.trim().trim_end_matches('/');
    let url = http::Url::parse(base)?;
    if !url.https && !http::is_loopback(&url.host) {
        return Err(NetError::Tls("the Graph address isn't https".into()));
    }
    let owner = match who {
        None => "/me".to_string(),
        Some(who) => {
            let who: String = who.trim().chars().filter(|c| !c.is_control()).take(320).collect();
            if !who.contains('@') {
                return Ok(None);
            }
            format!("/users/{}", seg(&who))
        }
    };
    let auth = format!("Bearer {token}");
    match photo_at(&format!("{base}{owner}"), &auth) {
        Err(NetError::Auth(m)) => {
            log::info!("photo: refused ({m})");
            Ok(None)
        }
        Err(NetError::No(m)) if m.starts_with("HTTP 403") => {
            log::info!("photo: refused ({m})");
            Ok(None)
        }
        r => r,
    }
}

impl Client {
    /// [`user_photo`] with the mail's own sign-in.
    pub fn user_photo(&self, who: Option<&str>) -> Result<Option<Vec<u8>>> {
        user_photo(&self.base, self.auth.trim_start_matches("Bearer "), who)
    }

    /// The picture of the contact with Graph's `id`, in the account's own contacts: `None` when
    /// it has none.
    pub(crate) fn contact_photo(&self, id: &str) -> Result<Option<Vec<u8>>> {
        one_photo(&self.url(&format!("/me/contacts/{}/photo/$value", seg(id))), &self.auth)
    }

    /// Give the contact with Graph's `id` the picture `data` (in place of the one it had).
    /// Microsoft 365 can't take one away: its `profilePhoto` is deleted for users and groups
    /// alone.
    pub(crate) fn set_contact_photo(&self, id: &str, data: &[u8]) -> Result<()> {
        if data.is_empty() || data.len() > crate::ews::MAX_PHOTO {
            return Err(NetError::Protocol("the picture is too big".into()));
        }
        let kind = format!("image/{}", mime::picture_kind(data));
        self.send_raw("PUT", &format!("/me/contacts/{}/photo/$value", seg(id)), &kind, data.to_vec()).map(|_| ())
    }
}

/// The photo of whoever is at `owner` (`{base}/me`, `{base}/users/{address}`): the sized one,
/// else the one there is.
fn photo_at(owner: &str, auth: &str) -> Result<Option<Vec<u8>>> {
    for path in [SIZED, ANY_SIZE] {
        if let Some(p) = one_photo(&format!("{owner}/{path}"), auth)? {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// The picture at `url`: `None` when there's none there (HTTP 404, or nothing).
fn one_photo(url: &str, auth: &str) -> Result<Option<Vec<u8>>> {
    let r = Request::get(url, crate::ews::MAX_PHOTO).header("Authorization", auth).header("Prefer", PREFER);
    let resp = send_through_limits(&r)?;
    if resp.status == 404 {
        return Ok(None);
    }
    check(&resp)?;
    // An answer that isn't a picture (a proxy's page) isn't taken for one.
    if resp.header("Content-Type").is_some_and(|k| !k.trim().to_ascii_lowercase().starts_with("image/")) {
        return Err(NetError::Protocol("the photo isn't a picture".into()));
    }
    Ok((!resp.body.is_empty()).then_some(resp.body))
}
