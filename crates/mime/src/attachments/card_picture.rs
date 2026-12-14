//! A contact's picture as its card keeps it (vCard's `PHOTO`, inline): read out of the card for
//! showing it and for sending it to a server that keeps it apart from the card (Exchange's
//! contact photo), and told apart by its first bytes.

/// The largest picture read out of a card.
const MAX_PICTURE: usize = 512 * 1024;

/// A card's own photo, when its `PHOTO` is in it (vCard 3's `ENCODING=b`, vCard 4's `data:`
/// URI); `None` for one at a web address, or none.
pub fn card_photo(card: &mailcraft_model::vcard::Card) -> Option<Vec<u8>> {
    for line in &card.extra {
        let Some((head, value)) = line.split_once(':') else { continue };
        let mut parts = head.split(';');
        let name = parts.next().unwrap_or_default();
        // A group before the name (`item1.PHOTO`).
        let name = name.rsplit('.').next().unwrap_or(name);
        if !name.eq_ignore_ascii_case("PHOTO") || value.len() > MAX_PICTURE * 2 {
            continue;
        }
        let base64 = parts.any(|p| {
            let p = p.trim().to_ascii_lowercase();
            p == "encoding=b" || p == "encoding=base64"
        });
        let data = if base64 {
            value.to_string()
        } else {
            // A 4.0 value's escapes undone (`base64\,`, as RFC 6350 erratum 3845 writes it, and
            // `\;`, as Radicale writes it back).
            let value = value.trim().replace("\\,", ",").replace("\\;", ";");
            match value.split_once(',') {
                Some((kind, data)) if kind.to_ascii_lowercase().starts_with("data:image/") && kind.to_ascii_lowercase().ends_with(";base64") => {
                    data.to_string()
                }
                _ => continue,
            }
        };
        if let Some(bytes) = crate::decode_base64(&data).filter(|b| !b.is_empty() && b.len() <= MAX_PICTURE) {
            return Some(bytes);
        }
    }
    None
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
