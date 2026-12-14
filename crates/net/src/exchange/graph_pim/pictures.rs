//! A contact's picture on Exchange Online (gap 12): sent after its fields (`PUT
//! /me/contacts/{id}/photo/$value`), and read back as [`crate::exchange::pictures`] says, each
//! contact saying whether it has one by its `PidLidHasPicture` (MS-OXOCNTC), asked for with it.
//! Microsoft 365 can't take one away (Microsoft's `profilePhoto` delete is for users and groups
//! alone), so the engine doesn't offer that for these contacts.

use super::*;

/// `PidLidHasPicture` as Graph names an extended property: in `PSETID_Address`, id `0x8015`.
pub(super) const HAS_PICTURE: &str = "Boolean {00062004-0000-0000-C000-000000000046} Id 0x8015";

/// The `$expand` that has a contact come with whether it has a picture.
pub(super) fn has_picture_expand() -> String {
    format!("$expand=singleValueExtendedProperties($filter={})", crate::http::pct(&format!("id eq '{HAS_PICTURE}'")))
}

/// Whether a contact as Graph gave it has a picture.
pub(super) fn has_picture(v: &Value) -> bool {
    crate::graph::extended(v, HAS_PICTURE).is_some_and(|x| x.trim().eq_ignore_ascii_case("true"))
}

/// Send `card`'s picture, when it has one, to the contact with Graph's `id`, just stored: a
/// failure is said, the contact's fields being stored all the same.
pub(super) fn send(c: &Client, id: &str, card: &Card, out: &mut DavSync) {
    let Some(picture) = mailcraft_mime::card_photo(card) else { return };
    if let Err(e) = c.set_contact_photo(id, &picture) {
        out.errors.push(format!("{}: its picture: {e}", card.display()));
    }
}
