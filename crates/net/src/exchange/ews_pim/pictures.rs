//! A contact's picture on on-premises Exchange (gap 12): a file attachment of the contact's,
//! marked `IsContactPhoto` (Exchange 2010 and later), as Outlook keeps one. It's sent after the
//! contact is made (`CreateAttachment`; a changed contact is made again, so its picture goes
//! with it each time, and one taken away here isn't sent), and read back as
//! [`crate::exchange::pictures`] says, the contact's listing naming the attachment.

use super::*;
use crate::ews::MAX_PHOTO;

/// The name Outlook gives a contact's picture.
const NAME: &str = "ContactPicture.jpg";

/// The contact's picture attachment, as its item lists it: its id, when it's marked as the
/// contact's photo and isn't larger than [`MAX_PHOTO`].
pub(super) fn picture_id(it: &El) -> Option<String> {
    let a = it.child("Attachments")?.children("FileAttachment").find(|a| a.text_of("IsContactPhoto").is_some_and(|v| v.trim() == "true"))?;
    if a.text_of("Size").and_then(|n| n.trim().parse::<usize>().ok()).is_some_and(|n| n > MAX_PHOTO) {
        return None;
    }
    a.child("AttachmentId")?.attr("Id").map(str::to_string)
}

/// The picture in the attachment `id`: `None` when it has no content.
pub(super) fn read(c: &Client, id: &str) -> Result<Option<Vec<u8>>> {
    let m = c.call_one(&format!("<m:GetAttachment><m:AttachmentIds><t:AttachmentId Id=\"{}\"/></m:AttachmentIds></m:GetAttachment>", esc(id)))?;
    let Some(data) = m.find("Content").map(|e| e.text.trim()).filter(|d| !d.is_empty()) else { return Ok(None) };
    // Base64 is four characters for three bytes: one too big isn't decoded at all.
    if data.len() / 4 * 3 > MAX_PHOTO {
        return Err(NetError::Protocol("the picture is too big".into()));
    }
    crate::ews::unb64(data).map(Some).ok_or_else(|| NetError::Protocol("the picture isn't base64".into()))
}

/// Give the contact just made (its `id` and `change_key`) `card`'s picture, when it has one:
/// the contact's version after, which the attachment changed.
pub(super) fn send(c: &Client, id: &str, change_key: &str, card: &Card) -> Result<Option<String>> {
    let Some(picture) = mailcraft_mime::card_photo(card) else { return Ok(None) };
    if picture.len() > MAX_PHOTO {
        return Err(NetError::Protocol("the picture is too big".into()));
    }
    let kind = mailcraft_mime::picture_kind(&picture);
    let m = c.call_one(&format!(
        "<m:CreateAttachment><m:ParentItemId Id=\"{}\" ChangeKey=\"{}\"/><m:Attachments><t:FileAttachment><t:Name>{NAME}</t:Name>\
         <t:ContentType>image/{kind}</t:ContentType><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>{}</t:Content>\
         </t:FileAttachment></m:Attachments></m:CreateAttachment>",
        esc(id),
        esc(change_key),
        mailcraft_model::base64::encode(&picture)
    ))?;
    Ok(m.find("AttachmentId").and_then(|a| a.attr("RootItemChangeKey")).map(str::to_string))
}
