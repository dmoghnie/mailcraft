//! A message that says a file comes with it when none does ([`super::SendCheck::NoAttachment`]):
//! asked about before it goes, as Outlook's attachment reminder and Gmail ask.

use mailcraft_mime::rich;

/// The text the user wrote: what comes before the original of a reply or forward (its rule, an
/// empty paragraph drawn as a line) and before the signature (its `-- ` line).
pub(crate) fn own_text<'a>(body: &'a str, styles: &rich::Styles) -> &'a str {
    let mut end = 0;
    for (i, line) in body.split('\n').enumerate() {
        if styles.paras.get(i).is_some_and(|p| p.rule) || matches!(line.trim_end(), "--" | "-- ") {
            break;
        }
        end += line.len() + 1;
    }
    body.get(..end.min(body.len())).unwrap_or(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_text_ends_at_the_signature_or_the_original() {
        let body = "See the frames.\n\n-- \nRiley\n\nFrom: Zoe\nI attached the key.";
        assert_eq!(own_text(body, &rich::Styles::plain(body)), "See the frames.\n\n");
        let body = "Thanks!\n\nFrom: Zoe\nI attached the key.";
        let mut styles = rich::Styles::plain(body);
        if let Some(p) = styles.paras.get_mut(2) {
            p.rule = true;
        }
        assert_eq!(own_text(body, &styles), "Thanks!\n\n");
        assert_eq!(own_text("No quote here", &rich::Styles::plain("No quote here")), "No quote here");
    }
}
