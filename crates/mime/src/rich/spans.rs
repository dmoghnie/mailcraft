//! A styled text as formatted lines ([`RichText`]), as a message's HTML is read into: what a
//! table's cell in a message being written holds once it's typed in (gap 21), written out with
//! the table as any cell is.

use super::*;

/// How big text of `points` is, in the pixels a [`Span`] says (as [`crate::html::fonts::points`]
/// reads them back).
fn pixels(points: u8) -> u16 {
    u16::from(points).saturating_mul(4).saturating_add(1) / 3
}

/// `text` with `styles` as formatted lines, a line a paragraph: each run of characters alike a
/// span with their bold, italic, underline, strikethrough, code, size, typeface, colours and
/// link. Pictures are left out (a table's cell holds none), and so are a paragraph's list,
/// indent and alignment: only the text's own look is kept.
pub fn to_spans(text: &str, styles: &Styles) -> RichText {
    let mut st = styles.clone();
    st.fit(text);
    paragraphs(text)
        .into_iter()
        .map(|(line, start)| {
            let mut spans: Vec<Span> = Vec::new();
            let mut last: Option<usize> = None;
            for (i, ch) in line.chars().enumerate() {
                if ch == PICTURE {
                    continue;
                }
                let at = start + i;
                match (last, spans.last_mut()) {
                    (Some(prev), Some(sp)) if st.same(prev, at) => sp.text.push(ch),
                    _ => spans.push(span_of(ch, st.look(at))),
                }
                last = Some(at);
            }
            spans
        })
        .collect()
}

/// A span of `ch` in style `s`.
fn span_of(ch: char, s: &Style) -> Span {
    Span {
        text: ch.to_string(),
        bold: s.bold,
        italic: s.italic,
        underline: s.underline,
        strike: s.strike,
        code: s.mono,
        link: s.link.clone().filter(|l| safe_link(l)),
        color: s.color,
        background: s.highlight,
        size: s.size.map(pixels),
        font: s.font.as_deref().and_then(font_name),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every size offered comes back as itself once read as a message's pixels.
    #[test]
    fn sizes_come_back_as_they_were() {
        for pt in SIZES {
            assert_eq!(crate::html::fonts::points(f32::from(pixels(pt))), Some(pt), "{pt}");
        }
    }

    /// Runs alike are one span; a picture and a paragraph's layout are left out; a link that
    /// isn't safe to write isn't kept.
    #[test]
    fn runs_alike_are_one_span() {
        let text = "Bold then\u{FFFC} link\nNext";
        let mut st = Styles::plain(text);
        st.restyle(text, 0..4, |s| Style { bold: true, ..s.clone() });
        st.restyle(text, 11..15, |s| Style { link: Some("https://studio.example/".into()), underline: true, ..s.clone() });
        st.relayout(text, 15..16, |p| p.list = List::Bullet);
        let lines = to_spans(text, &st);
        let seen: Vec<Vec<(&str, bool, bool)>> =
            lines.iter().map(|l| l.iter().map(|s| (s.text.as_str(), s.bold, s.link.is_some())).collect()).collect();
        assert_eq!(seen, [vec![("Bold", true, false), (" then ", false, false), ("link", false, true)], vec![("Next", false, false)]]);
        assert!(lines[0][2].underline);
        let mut bad = Styles::plain("x");
        bad.restyle("x", 0..1, |s| Style { link: Some("javascript:alert(1)".into()), ..s.clone() });
        assert_eq!(to_spans("x", &bad)[0][0].link, None);
    }
}
