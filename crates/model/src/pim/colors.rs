//! A calendar's colour from its server (issue #337): CalDAV's `calendar-color` (Apple's
//! property, which Nextcloud, SOGo, Radicale and Apple's Calendar keep) and Microsoft Graph's
//! `hexColor`; and the colour the user chose for it (gap 27), one of the palette's or any.

use serde::{Deserialize, Serialize};

mod css;

/// The eight colours categories and calendars are chosen from (red, orange, green, blue,
/// purple, yellow, teal, pink), as drawn on a light pane.
pub const PALETTE: [[u8; 3]; 8] = [
    [0xD1, 0x34, 0x38],
    [0xE0, 0x7A, 0x1F],
    [0x2E, 0x8B, 0x57],
    [0x2F, 0x6D, 0xD4],
    [0x8A, 0x4F, 0xC7],
    [0xC9, 0xA2, 0x00],
    [0x1C, 0x95, 0x9F],
    [0xB0, 0x4A, 0x8C],
];

/// The colour chosen for a calendar: one of the [`PALETTE`]'s by index (kept as a number, as
/// choices were before any colour could be), or any (kept as `[red, green, blue]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChosenColor {
    Palette(u8),
    Rgb([u8; 3]),
}

impl ChosenColor {
    /// Its red, green and blue (a palette's index past its end wraps round).
    pub fn rgb(self) -> [u8; 3] {
        match self {
            ChosenColor::Palette(i) => PALETTE.get(usize::from(i) % PALETTE.len()).copied().unwrap_or_default(),
            ChosenColor::Rgb(c) => c,
        }
    }
}

/// A calendar file's own colour (gap 27): RFC 7986's `COLOR`, a colour's CSS name
/// (`turquoise`), or Apple's `X-APPLE-CALENDAR-COLOR`, written as a server writes one
/// ([`server_color`]); some publishers give `COLOR` that way too. Anything else is `None`.
pub fn file_color(said: &str) -> Option<[u8; 3]> {
    let s = said.trim();
    if s.starts_with('#') { server_color(s) } else { css::named(s).or_else(|| server_color(s)) }
}

/// A colour as a server keeps it: `#RRGGBB`.
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// A colour as servers say it: `#RRGGBB` (Nextcloud, SOGo, Graph), `#RRGGBBAA` (Apple's
/// Calendar adds the alpha), or shortened as CSS has it (`#RGB`, `#RGBA`); the `#` may be left
/// out. Its red, green and blue: the alpha is left out, as a calendar is drawn whole. Anything
/// else (a colour's name, nothing) is `None`, and the calendar takes a colour in turn.
pub fn server_color(said: &str) -> Option<[u8; 3]> {
    let s = said.trim();
    let hex = s.strip_prefix('#').unwrap_or(s);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let at = |from: usize, len: usize| hex.get(from..from.saturating_add(len)).and_then(|d| u8::from_str_radix(d, 16).ok());
    match hex.len() {
        // A shortened digit stands for itself twice (`#F80` is `#FF8800`).
        3 | 4 => Some([at(0, 1)?.saturating_mul(17), at(1, 1)?.saturating_mul(17), at(2, 1)?.saturating_mul(17)]),
        6 | 8 => Some([at(0, 2)?, at(2, 2)?, at(4, 2)?]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_colours_are_read_as_each_says_them() {
        // Nextcloud and SOGo; Apple's with its alpha; Graph's; CSS's short forms.
        assert_eq!(server_color("#0082c9"), Some([0x00, 0x82, 0xC9]));
        assert_eq!(server_color("#FF2968FF"), Some([0xFF, 0x29, 0x68]));
        assert_eq!(server_color(" #FF2968 \n"), Some([0xFF, 0x29, 0x68]));
        assert_eq!(server_color("ff8c00"), Some([0xFF, 0x8C, 0x00]));
        assert_eq!(server_color("#F80"), Some([0xFF, 0x88, 0x00]));
        assert_eq!(server_color("#F80C"), Some([0xFF, 0x88, 0x00]));
    }

    #[test]
    fn a_colour_chosen_is_kept_as_it_was_and_written_as_servers_keep_it() {
        // A choice kept before any colour could be (a palette's index) reads as one.
        let kept: std::collections::BTreeMap<String, ChosenColor> = serde_json::from_str(r#"{"a": 3, "b": [1, 130, 201]}"#).unwrap();
        assert_eq!(kept["a"], ChosenColor::Palette(3));
        assert_eq!(kept["b"], ChosenColor::Rgb([1, 130, 201]));
        assert_eq!(serde_json::to_string(&kept).unwrap(), r#"{"a":3,"b":[1,130,201]}"#);
        assert_eq!(hex(kept["a"].rgb()), "#2F6DD4");
        assert_eq!(hex(kept["b"].rgb()), "#0182C9");
        assert_eq!(server_color(&hex([0xFF, 0x29, 0x68])), Some([0xFF, 0x29, 0x68]), "read back as written");
        assert_eq!(ChosenColor::Palette(11).rgb(), PALETTE[3]);
        assert!(serde_json::from_str::<ChosenColor>("\"red\"").is_err());
        assert!(serde_json::from_str::<ChosenColor>("300").is_err());
    }

    #[test]
    fn a_calendar_files_colour_is_read_by_its_name_or_as_servers_write_it() {
        assert_eq!(file_color("turquoise"), Some([0x40, 0xE0, 0xD0]));
        assert_eq!(file_color(" DarkOrange "), Some([0xFF, 0x8C, 0x00]));
        assert_eq!(file_color("rebeccapurple"), Some([0x66, 0x33, 0x99]));
        assert_eq!(file_color("aliceblue"), Some([0xF0, 0xF8, 0xFF]), "the first");
        assert_eq!(file_color("yellowgreen"), Some([0x9A, 0xCD, 0x32]), "the last");
        assert_eq!(file_color("#FF2968FF"), Some([0xFF, 0x29, 0x68]));
        assert_eq!(file_color("0082c9"), Some([0x00, 0x82, 0xC9]));
        for bad in ["", "turquoise2", "dark orange", "#turquoise", "transparent", "currentcolor", "ﬁrebrick", &"red".repeat(100)] {
            assert_eq!(file_color(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn what_isnt_a_colour_is_none() {
        for bad in ["", "#", "red", "#12345", "#1234567", "#GG0000", "#+12345", "#12 456", "#١٢٣", "#ffééff", "#000000000", "##000000"] {
            assert_eq!(server_color(bad), None, "{bad:?}");
        }
    }
}
