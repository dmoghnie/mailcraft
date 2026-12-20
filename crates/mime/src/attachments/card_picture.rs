//! A contact's picture as its card keeps it (vCard's `PHOTO`, inline): read out of the card for
//! showing it and for sending it to a server that keeps it apart from the card (Exchange's
//! contact photo), and told apart by its first bytes.

/// A card's own photo, when its `PHOTO` is in it (vCard 3's `ENCODING=b`, 2.1's bare `BASE64`,
/// vCard 4's `data:` URI); `None` for one at a web address, or none.
pub fn card_photo(card: &mailcraft_model::vcard::Card) -> Option<Vec<u8>> {
    crate::vcard_photo(&card.extra)
}

/// The kind of picture `data` is, by its first bytes, as a media type's second half (`png`,
/// `gif`, `webp`); `jpeg` for any other.
pub fn picture_kind(data: &[u8]) -> &'static str {
    if data.starts_with(b"\x89PNG") {
        "png"
    } else if data.starts_with(b"GIF8") {
        "gif"
    } else if data.get(..4) == Some(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        "jpeg"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_told_by_its_first_bytes() {
        assert_eq!(picture_kind(b"\x89PNG\r\n\x1a\n"), "png");
        assert_eq!(picture_kind(b"GIF89a"), "gif");
        assert_eq!(picture_kind(b"RIFF\0\0\0\0WEBPVP8 "), "webp");
        assert_eq!(picture_kind(b"\xff\xd8\xff\xe0"), "jpeg");
        assert_eq!(picture_kind(b""), "jpeg");
    }
}
