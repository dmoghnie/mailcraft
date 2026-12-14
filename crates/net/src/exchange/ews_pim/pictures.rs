//! A contact's picture on on-premises Exchange (gap 12): a file attachment of the contact's,
//! marked `IsContactPhoto` (Exchange 2010 and later), as Outlook keeps one. It's sent after the
//! contact is made (`CreateAttachment`; a changed contact is made again, so its picture goes
//! with it each time, and one taken away here isn't sent), and read back as
//! [`crate::exchange::pictures`] says, the contact's listing naming the attachment. One there
//! that the card hasn't (not read yet, or one that couldn't be) is taken from the contact before
//! it's made again, for the new one ([`carried`]): made again without it, a change here took
//! the picture away there.

use super::*;
use crate::ews::MAX_PHOTO;

/// The name Outlook gives a contact's picture.
const NAME: &str = "ContactPicture.jpg";

/// The largest picture there taken to the contact made in place of its own ([`carried`]):
/// larger than one read to be shown ([`MAX_PHOTO`]), so one too big for that is kept all the
/// same.
const MAX_CARRIED: usize = 8 * 1024 * 1024;

/// A contact's picture as its item lists it: the attachment's id, and its size when it's said.
pub(super) struct Listed {
    id: String,
    size: Option<usize>,
}

/// The contact's picture attachment, as its item lists it: the one marked as the contact's
/// photo, whatever its size.
pub(super) fn listed(it: &El) -> Option<Listed> {
    let a = it.child("Attachments")?.children("FileAttachment").find(|a| a.text_of("IsContactPhoto").is_some_and(|v| v.trim() == "true"))?;
    let size = a.text_of("Size").and_then(|n| n.trim().parse::<usize>().ok());
    Some(Listed { id: a.child("AttachmentId")?.attr("Id")?.to_string(), size })
}

/// The picture `p`, to be shown: `None` when it has no content. One larger than [`MAX_PHOTO`]
/// is refused, and not asked for when its listing says it's that.
pub(super) fn read(c: &Client, p: &Listed) -> Result<Option<Vec<u8>>> {
    if p.size.is_some_and(|n| n > MAX_PHOTO) {
        return Err(NetError::Protocol("the picture is too big".into()));
    }
    content(c, &p.id, MAX_PHOTO)
}

/// The content of the attachment `id`, at most `max` bytes: `None` when it has none.
fn content(c: &Client, id: &str, max: usize) -> Result<Option<Vec<u8>>> {
    let m = c.call_one(&format!("<m:GetAttachment><m:AttachmentIds><t:AttachmentId Id=\"{}\"/></m:AttachmentIds></m:GetAttachment>", esc(id)))?;
    let Some(data) = m.find("Content").map(|e| e.text.trim()).filter(|d| !d.is_empty()) else { return Ok(None) };
    // Base64 is four characters for three bytes: one too big isn't decoded at all.
    if data.len() / 4 * 3 > max {
        return Err(NetError::Protocol("the picture is too big".into()));
    }
    crate::ews::unb64(data).map(Some).ok_or_else(|| NetError::Protocol("the picture isn't base64".into()))
}

/// The picture the contact `id` has there, for the contact made again in its place: `None` when
/// it has none, or the contact is gone.
pub(super) fn carried(c: &Client, id: &str) -> Result<Option<Vec<u8>>> {
    let m = c.call_one(&format!(
        "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"item:Attachments\"/>\
         </t:AdditionalProperties></m:ItemShape><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
        esc(id)
    ));
    let m = match m {
        Ok(m) => m,
        Err(e) if crate::ews::gone(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(p) = m.child("Items").and_then(|i| i.kids.first()).and_then(listed) else { return Ok(None) };
    if p.size.is_some_and(|n| n > MAX_CARRIED) {
        return Err(NetError::Protocol("the picture is too big to keep".into()));
    }
    content(c, &p.id, MAX_CARRIED)
}

/// Give the contact just made (its `id` and `change_key`) the `picture`: the contact's version
/// after, which the attachment changed.
pub(super) fn send(c: &Client, id: &str, change_key: &str, picture: &[u8]) -> Result<Option<String>> {
    if picture.is_empty() || picture.len() > MAX_CARRIED {
        return Err(NetError::Protocol("the picture is too big".into()));
    }
    let kind = mailcraft_mime::picture_kind(picture);
    let m = c.call_one(&format!(
        "<m:CreateAttachment><m:ParentItemId Id=\"{}\" ChangeKey=\"{}\"/><m:Attachments><t:FileAttachment><t:Name>{NAME}</t:Name>\
         <t:ContentType>image/{kind}</t:ContentType><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>{}</t:Content>\
         </t:FileAttachment></m:Attachments></m:CreateAttachment>",
        esc(id),
        esc(change_key),
        mailcraft_model::base64::encode(picture)
    ))?;
    Ok(m.find("AttachmentId").and_then(|a| a.attr("RootItemChangeKey")).map(str::to_string))
}
