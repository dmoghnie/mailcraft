//! HTML nested deeper than any mail is (tables left open one in another by the thousand, say),
//! made quick for the text converter. Its time grows with each table around a line: it copies
//! each line of a cell into the table's, once for each table around it, padded out to the
//! cell's width (a megabyte of paragraphs in forty tables left open took nearly two minutes in a
//! test build). So the tables it reads stay few: past [`MAX_KEPT`] one in another, or more of the message inside
//! them than [`TABLE_WORK`] times its size all told, the tables that only wrap what they hold
//! (one cell) are read as blocks, and of those with columns, the innermost past the first
//! [`MAX_KEPT`] or past [`KEPT_WORK`] times the message are too ([`for_converter`]). Boxes
//! (`div`, `blockquote`), or elements of any kind, one in another by the thousand are read as
//! words and links, flat ([`flattened`]).
//! The layout, whose time grows with each table nested as well, isn't drawn past
//! [`MAX_TABLES`] ([`too_deep`]). Mail as written, newsletters with a dozen tables one in
//! another included, is read as it came.

use std::borrow::Cow;

use mailcraft_model::work::scanned;

/// Tables open one in another past which a message isn't laid out ([`too_deep`]).
const MAX_TABLES: usize = 48;
/// Boxes (`div`, `blockquote`) open one in another past which HTML is read flat.
const MAX_BOXES: usize = 2048;
/// Elements of any kind open one in another past which HTML is read flat
/// ([`elements_too_deep`]): the converter looks down those open for what a closing tag ends, or
/// for a paragraph to end before one starts, and a hundred thousand spans left open, each
/// closing tag after them closing nothing, took minutes.
const MAX_ELEMENTS: usize = 2048;
/// Words' marks (`<b>`, `<i>`…) kept one in another in HTML read flat, at most ([`flattened`]):
/// the converter looks down them too.
const MAX_MARKS: usize = 64;
/// Tables the text converter is given one in another, at most ([`for_converter`]): as deep as a
/// layout draws them ([`crate::layout`]'s own), and more than mail nests tables with columns.
const MAX_KEPT: usize = 12;
/// The text converter's work for tables, as the sizes of all of them (each line is copied once
/// for each table around it), past which they're read as [`for_converter`] says: so many times
/// the message's size. A newsletter nests its text four to eight tables deep.
const TABLE_WORK: usize = 8;
/// Of the message's size, how many times the tables with columns that are kept may hold in all
/// ([`for_converter`]): a message's columns, and the columns in those, hold it about once each.
const KEPT_WORK: usize = 2;
/// The parts of a table that hold nothing (`<col>`, which never closes): left out with it.
const TABLE_COLUMNS: &[&str] = &["col", "colgroup"];

/// The tags of `html` in order, outside comments and the text of `script`, `style`, `textarea`
/// and `title`, each as (its name, lowercase; whether it ends an element; where it is): the one
/// pass each reading here makes, linear in `html`.
fn tags(html: &str, mut each: impl FnMut(&str, bool, std::ops::Range<usize>) -> bool) {
    let bytes = html.as_bytes();
    let mut at = 0;
    let mut raw: Option<&'static str> = None;
    while let Some(lt) = bytes.get(at..).and_then(|b| scanned(b, b.iter().position(|&c| c == b'<'))).map(|p| p + at) {
        if bytes.get(lt..lt + 4) == Some(b"<!--") {
            at = html.get(lt + 4..).and_then(|s| scanned(s, s.find("-->"))).map_or(bytes.len(), |e| lt + 4 + e + 3);
            continue;
        }
        let end = bytes.get(lt + 1).is_some_and(|&c| c == b'/');
        let start = lt + 1 + usize::from(end);
        let name_len = bytes.get(start..).map_or(0, |b| b.iter().take_while(|c| c.is_ascii_alphanumeric()).count());
        // Not a tag (`<` and no name), or, inside a raw text element, not its own end tag: on
        // from the next byte, before its end is looked for. Looked for first, a megabyte of
        // `<<<<` was read from each `<` to the end of the message, and took minutes.
        let name = html.get(start..start + name_len).unwrap_or_default().to_ascii_lowercase();
        if name_len == 0 || raw.is_some_and(|r| !(end && name == r)) {
            at = lt + 1;
            continue;
        }
        // The tag's end, past quoted values (a `>` in one doesn't end it), as a browser finds it.
        let close = crate::html::tag_end(bytes, start + name_len).unwrap_or(bytes.len());
        let next = (close + 1).min(bytes.len());
        if raw.is_some() {
            // Inside a raw text element only its own end tag counts: this is it.
            raw = None;
        } else if !end {
            raw = ["script", "style", "textarea", "title"].into_iter().find(|r| *r == name);
        }
        if !each(&name, end, lt..next) {
            return;
        }
        at = next;
    }
}

/// Whether `html` nests tables, or boxes, past what any mail does: it isn't laid out.
pub(crate) fn too_deep(html: &str) -> bool {
    // Too few to nest that deep: looked at no further.
    let lower = html.as_bytes();
    let count = |needle: &[u8]| lower.windows(needle.len()).filter(|w| w.eq_ignore_ascii_case(needle)).count();
    if count(b"<table") <= MAX_TABLES && count(b"<div") + count(b"<blockquote") <= MAX_BOXES {
        return false;
    }
    let (mut tables, mut boxes, mut deep) = (0usize, 0usize, false);
    tags(html, |name, end, _| {
        let depth = match name {
            "table" => &mut tables,
            "div" | "blockquote" => &mut boxes,
            _ => return true,
        };
        *depth = if end { depth.saturating_sub(1) } else { depth.saturating_add(1) };
        deep = tables > MAX_TABLES || boxes > MAX_BOXES;
        !deep
    });
    deep
}

/// `html` as the text converter is given it, its work in proportion to `html` however deep its
/// tables nest: as it is, when its tables are few and shallow; with the tables that only wrap
/// what they hold, and those with columns nested past what's kept ([`MAX_KEPT`], [`KEPT_WORK`]),
/// read as blocks, when they nest deep or hold much of it ([`TABLE_WORK`]); flat when its boxes
/// nest past [`MAX_BOXES`], before or after, or its elements past [`MAX_ELEMENTS`].
pub(crate) fn for_converter(html: &str) -> Cow<'_, str> {
    let bytes = html.as_bytes();
    let count = |needle: &[u8]| bytes.windows(needle.len()).filter(|w| w.eq_ignore_ascii_case(needle)).count();
    // Too few to nest deep or hold the message many times over: looked at no further.
    let starts = bytes.windows(2).filter(|w| w.first() == Some(&b'<') && w.get(1).is_some_and(u8::is_ascii_alphabetic)).count();
    if starts <= MAX_ELEMENTS && count(b"<table") <= TABLE_WORK {
        return Cow::Borrowed(html);
    }
    if boxes_too_deep(html) || elements_too_deep(html) {
        return Cow::Owned(flattened(html));
    }
    let tables = tables(html);
    let work = tables.iter().fold(0usize, |sum, t| sum.saturating_add(t.size));
    let deepest = tables.iter().map(|t| t.depth + 1).max().unwrap_or(0);
    if deepest <= MAX_KEPT && work <= html.len().saturating_mul(TABLE_WORK) {
        return Cow::Borrowed(html);
    }
    let unnested = as_blocks(html, &kept(&tables, html.len()));
    // Its parts made boxes, they may nest them deep (cells never closed, each in the last).
    match boxes_too_deep(&unnested) {
        true => Cow::Owned(flattened(&unnested)),
        false => Cow::Owned(unnested),
    }
}

/// Whether boxes nest past [`MAX_BOXES`] in `html`.
fn boxes_too_deep(html: &str) -> bool {
    let (mut boxes, mut deep) = (0usize, false);
    tags(html, |name, end, _| {
        if matches!(name, "div" | "blockquote") {
            boxes = if end { boxes.saturating_sub(1) } else { boxes.saturating_add(1) };
            deep = boxes > MAX_BOXES;
        }
        !deep
    });
    deep
}

/// Elements that end with no closing tag (void ones, and those the next of their kind or what's
/// around them ends): not counted open ([`elements_too_deep`]).
fn ends_itself(name: &str) -> bool {
    super::void(name)
        || matches!(
            name,
            "p" | "li"
                | "dt"
                | "dd"
                | "tr"
                | "td"
                | "th"
                | "tbody"
                | "thead"
                | "tfoot"
                | "caption"
                | "colgroup"
                | "option"
                | "optgroup"
                | "rb"
                | "rt"
                | "rp"
                | "rtc"
        )
}

/// Whether elements nest past [`MAX_ELEMENTS`] in `html`, as a browser nests them, about: a
/// closing tag ends the innermost element of its name open and those inside it, and does nothing
/// when none is (each found without looking down those open).
fn elements_too_deep(html: &str) -> bool {
    // The elements open, by name, and each name's places among them.
    let mut open: Vec<String> = Vec::new();
    let mut places: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    let mut deep = false;
    tags(html, |name, end, _| {
        if ends_itself(name) {
            return true;
        }
        if !end {
            places.entry(name.to_string()).or_default().push(open.len());
            open.push(name.to_string());
            deep = open.len() > MAX_ELEMENTS;
        } else if let Some(&at) = places.get(name).and_then(|p| p.last()) {
            while open.len() > at {
                if let Some(inner) = open.pop()
                    && let Some(p) = places.get_mut(&inner)
                {
                    p.pop();
                }
            }
        }
        !deep
    });
    deep
}

/// A table in `html`, in the order they open ([`tables`]).
struct Table {
    /// The table it's in, by its place in the list.
    parent: Option<usize>,
    /// Tables around it.
    depth: usize,
    /// Cells straight in it (not in a table in one).
    cells: usize,
    /// Bytes from its start to its end (to the message's end when it's left open).
    size: usize,
}

/// The tables of `html` as its tags nest them, in one pass ([`tags`]).
fn tables(html: &str) -> Vec<Table> {
    let mut tables: Vec<Table> = Vec::new();
    // The tables open, by their place in `tables`, and where each starts.
    let mut open: Vec<(usize, usize)> = Vec::new();
    tags(html, |name, end, range| {
        match (name, end) {
            ("table", false) => {
                tables.push(Table { parent: open.last().map(|o| o.0), depth: open.len(), cells: 0, size: 0 });
                open.push((tables.len() - 1, range.start));
            }
            ("table", true) => {
                if let Some((i, start)) = open.pop()
                    && let Some(t) = tables.get_mut(i)
                {
                    t.size = range.end.saturating_sub(start);
                }
            }
            ("td" | "th", false) => {
                if let Some(t) = open.last().and_then(|o| tables.get_mut(o.0)) {
                    t.cells = t.cells.saturating_add(1);
                }
            }
            _ => {}
        }
        true
    });
    for (i, start) in open {
        if let Some(t) = tables.get_mut(i) {
            t.size = html.len().saturating_sub(start);
        }
    }
    tables
}

/// Which of `tables` stay tables for the text converter, for a message of `len` bytes: those
/// with columns (more than one cell), the outermost first, while fewer than [`MAX_KEPT`] of them
/// are around one and they hold no more than [`KEPT_WORK`] times the message in all.
fn kept(tables: &[Table], len: usize) -> Vec<bool> {
    let mut order: Vec<usize> = (0..tables.len()).collect();
    // The outermost first, in the order they come; a table's own before those in it.
    order.sort_by_key(|&i| tables.get(i).map_or(0, |t| t.depth));
    let mut keep = vec![false; tables.len()];
    // Tables kept around each, itself counted.
    let mut around = vec![0usize; tables.len()];
    let mut room = len.saturating_mul(KEPT_WORK);
    for i in order {
        let Some(t) = tables.get(i) else { continue };
        let outside = t.parent.and_then(|p| around.get(p).copied()).unwrap_or(0);
        let k = t.cells > 1 && outside < MAX_KEPT && t.size <= room;
        if k {
            room -= t.size;
        }
        if let (Some(slot), Some(depth)) = (keep.get_mut(i), around.get_mut(i)) {
            *slot = k;
            *depth = outside + usize::from(k);
        }
    }
    keep
}

/// Where a part of a table is in it: a row group (or its caption) holds rows, a row cells.
fn level(part: &str) -> Option<u8> {
    match part {
        "caption" | "tbody" | "thead" | "tfoot" => Some(1),
        "tr" => Some(2),
        "td" | "th" => Some(3),
        _ => None,
    }
}

/// Whether a table's tag (`<td …>`) carries what a style may hide it by, or what MailCraft marks
/// hidden with (`data-mailcraft-hidden`): kept as a box when the table is read as blocks. One
/// that only sizes or lines up the table goes, and nests nothing (each box open is looked
/// through by the converter for each paragraph that starts in it).
fn styled(tag: &str) -> bool {
    super::tags::attributes(tag).1.iter().any(|a| matches!(a.name.as_str(), "style" | "class" | "id" | "hidden") || a.name.starts_with("data-"))
}

/// A table open as [`as_blocks`] reads it.
struct Open {
    /// It stays a table.
    kept: bool,
    /// Read as blocks: its own tag written as a box ([`styled`]).
    boxed: bool,
    /// Its parts open, read as blocks: where each is in it ([`level`]), and whether it's a box.
    parts: Vec<(u8, bool)>,
}

/// `html` with the tables not `kept` read as blocks: each, and its parts, a `div` with its
/// attributes when they may hide it ([`styled`]), or gone; its `<col>`s gone. A part ends at the
/// next of its kind or one around it, as a browser ends it, so that a box hiding a cell never
/// hides what follows.
fn as_blocks(html: &str, kept: &[bool]) -> String {
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    let mut next = 0;
    // The tables open, in the same order as [`tables`] reads them.
    let mut open: Vec<Open> = Vec::new();
    tags(html, |name, end, range| {
        let tag = html.get(range.clone()).unwrap_or_default();
        // `<td …>` as `<div …>`: past its `<`, its `/` and its name.
        let boxed = |out: &mut String| {
            out.push_str(if end { "</div" } else { "<div" });
            out.push_str(tag.get(1 + usize::from(end) + name.len()..).unwrap_or(">"));
        };
        let close = |parts: &mut Vec<(u8, bool)>, from: u8, out: &mut String| {
            while let Some(&(l, b)) = parts.last()
                && l >= from
            {
                parts.pop();
                if b {
                    out.push_str("</div>");
                }
            }
        };
        match (name, end) {
            ("table", false) => {
                let k = kept.get(next).copied().unwrap_or(true);
                next += 1;
                let b = !k && styled(tag);
                if !k {
                    out.push_str(html.get(at..range.start).unwrap_or_default());
                    if b {
                        boxed(&mut out);
                    }
                    at = range.end;
                }
                open.push(Open { kept: k, boxed: b, parts: Vec::new() });
            }
            ("table", true) => {
                if let Some(mut t) = open.pop_if(|t| !t.kept) {
                    out.push_str(html.get(at..range.start).unwrap_or_default());
                    close(&mut t.parts, 0, &mut out);
                    if t.boxed {
                        out.push_str("</div>");
                    }
                    at = range.end;
                } else {
                    open.pop();
                }
            }
            (part, _) => {
                if let Some(t) = open.last_mut().filter(|t| !t.kept) {
                    let columns = TABLE_COLUMNS.contains(&part);
                    if let Some(l) = level(part).filter(|_| !columns) {
                        out.push_str(html.get(at..range.start).unwrap_or_default());
                        close(&mut t.parts, l, &mut out);
                        let b = !end && styled(tag);
                        if b {
                            boxed(&mut out);
                        }
                        if !end {
                            t.parts.push((l, b));
                        }
                        at = range.end;
                    } else if columns {
                        out.push_str(html.get(at..range.start).unwrap_or_default());
                        at = range.end;
                    }
                }
            }
        }
        true
    });
    out.push_str(html.get(at..).unwrap_or_default());
    out
}

/// The widest the prefixes the text converter writes before each line of a box one in another
/// may make a line in `dom`: `> ` for each `<blockquote>`, `* ` and the numbers of lists, `## `
/// of headings, the indent of a definition. Each line inside carries them all, written again at
/// each level, so the converter's time and text grow with them; HTML whose boxes left open put
/// a thousand `> ` before each of its lines took over half a minute and gigabytes. Read from
/// the tree as parsed (closing tags in the wrong places leave boxes open that the tags don't
/// show), in one pass with its own stack; once past `max`, it looks no further.
pub(crate) fn prefix_width(dom: &html2text::RcDom, max: usize) -> usize {
    let mut widest = 0;
    let mut stack = vec![(dom.document.clone(), 0usize)];
    while let Some((node, width)) = stack.pop() {
        widest = widest.max(width);
        if widest > max {
            return widest;
        }
        // Borrowed elsewhere (it isn't): counted as too deep rather than unread.
        let Ok(children) = node.children.try_borrow() else { return max.saturating_add(1) };
        for child in children.iter() {
            stack.push((child.clone(), width.saturating_add(prefix_of(child))));
        }
    }
    widest
}

/// The prefix the text converter writes before a line in `node` ([`prefix_width`]), at least as
/// wide: an `<ol>`'s is its widest number (from its `start`, one for each `<li>` in it) and `. `.
fn prefix_of(node: &html2text::Handle) -> usize {
    /// `-9223372036854775808. `: the widest an `<ol>`'s numbers are.
    const NUMBER_MAX: usize = 22;
    let html2text::Element { name, attrs, .. } = &node.data else { return 0 };
    match &*name.local {
        "blockquote" | "ul" | "dd" => 2,
        h @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => h.get(1..).and_then(|n| n.parse::<usize>().ok()).map_or(7, |n| n + 1),
        "ol" => {
            let (Ok(attrs), Ok(children)) = (attrs.try_borrow(), node.children.try_borrow()) else { return NUMBER_MAX };
            let items = children.iter().filter(|c| matches!(&c.data, html2text::Element { name, .. } if &*name.local == "li")).count();
            let start = attrs.iter().find(|a| &*a.name.local == "start").map_or(1, |a| a.value.parse::<i64>().unwrap_or(1));
            let last = i64::try_from(items.saturating_sub(1)).ok().and_then(|n| start.checked_add(n));
            last.map_or(NUMBER_MAX, |last| format!("{start}. ").len().max(format!("{last}. ").len()))
        }
        _ => 0,
    }
}

/// `html` with nothing nested: each block's tags a line break (one where several come together,
/// with nothing between them: a table's every tag one, its words were past the lines read),
/// links, pictures and what marks words (bold, italic…, [`MAX_MARKS`] one in another) as they
/// were, everything else left out but its text.
pub(crate) fn flattened(html: &str) -> String {
    const KEPT: &[&str] = &["a", "img", "br", "head", "style", "script", "title"];
    const MARKS: &[&str] = &["b", "strong", "i", "em", "u", "s", "strike", "code"];
    const BLOCKS: &[&str] =
        &["p", "div", "table", "tr", "li", "ul", "ol", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "pre", "hr", "dl", "dt", "dd", "center"];
    let mut out = String::with_capacity(html.len() / 2);
    let mut at = 0;
    // The marks kept open, of each of [`MARKS`]: no more than [`MAX_MARKS`] one in another, a
    // closing one kept only when one of its kind is.
    let mut marks = [0usize; MARKS.len()];
    // Nothing shown since the last line break written.
    let mut broken = false;
    tags(html, |name, end, range| {
        let before = html.get(at..range.start).unwrap_or_default();
        broken &= before.trim().is_empty();
        out.push_str(before);
        let mark = MARKS.iter().position(|m| *m == name).and_then(|i| marks.get(i).copied().map(|n| (i, n)));
        let kept_mark = match mark {
            Some((i, n)) if end && n > 0 => marks.get_mut(i).map(|n| *n -= 1).is_some(),
            Some((i, _)) if !end && marks.iter().sum::<usize>() < MAX_MARKS => marks.get_mut(i).map(|n| *n += 1).is_some(),
            _ => false,
        };
        if KEPT.contains(&name) || kept_mark {
            out.push_str(html.get(range.clone()).unwrap_or_default());
            broken &= !matches!(name, "a" | "img");
        } else if BLOCKS.contains(&name) {
            if !broken {
                out.push_str("<br>");
            }
            broken = true;
        } else if matches!(name, "td" | "th") {
            out.push(' ');
        }
        at = range.end;
        true
    });
    out.push_str(html.get(at..).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A megabyte of tables left open one in another, each with a box and a link.
    fn tables_left_open() -> String {
        let unit = r#"<table><tr><td><div><a href="https://x.example/a">link</a>"#;
        unit.repeat(1_000_000 / unit.len())
    }

    /// A megabyte of `<` with no name after it, or of `<a` in a `style` left open, after enough
    /// tables to be looked through.
    fn stray_angle_brackets() -> impl Iterator<Item = String> {
        let tables = "<table></table>".repeat(MAX_TABLES + 1);
        ["<".repeat(1 << 20), "< ".repeat(1 << 19), format!("<style>{}", "<a ".repeat(1 << 18)), "<\"".repeat(1 << 19)]
            .into_iter()
            .map(move |junk| format!("{tables}{junk}"))
    }

    /// How long those take: `cargo test --release -p mailcraft-mime --lib how_long_deep_html_takes -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement: run in release"]
    fn how_long_deep_html_takes() {
        let raw = format!("Content-Type: text/html\r\n\r\n{}", tables_left_open());
        let started = std::time::Instant::now();
        let _ = crate::parse(raw.as_bytes());
        println!("MEASURE a megabyte of tables left open: {} ms", started.elapsed().as_millis());
        for html in stray_angle_brackets() {
            let started = std::time::Instant::now();
            let _ = (too_deep(&html), flattened(&html));
            println!("MEASURE a megabyte of {:?}: {} ms", &html[735..745], started.elapsed().as_millis());
        }
    }

    /// Found in review: tables left open one in another (a cell, a box, a link, again and
    /// again) took seconds to read at 64 KB, and over ten minutes at a megabyte, in the text
    /// converter and the layout. Read flat, they take no time, their words and links kept; mail
    /// that nests as mail does is read as before.
    #[test]
    fn tables_left_open_by_the_thousand_are_read_flat_and_quick() {
        let html = tables_left_open();
        assert!(too_deep(&html));
        // The work counted: the bytes looked through, held in proportion to the message.
        let raw = format!("Content-Type: text/html\r\n\r\n{html}");
        let p = mailcraft_model::work::linear(raw.len(), || crate::parse(raw.as_bytes())).unwrap();
        assert!(p.text.contains("link") && p.text.contains("https://x.example/a"), "{:?}", &p.text[..p.text.len().min(200)]);
        assert!(p.rich.iter().flatten().any(|s| s.link.as_deref() == Some("https://x.example/a")));
        // As mail nests: as before.
        let nested = format!("{}<p>Deep</p>{}", "<table><tr><td>".repeat(MAX_TABLES), "</td></tr></table>".repeat(MAX_TABLES));
        assert!(!too_deep(&nested));
        assert!(!too_deep(&"<div>".repeat(MAX_BOXES)));
        assert!(too_deep(&"<div>".repeat(MAX_BOXES + 1)));
        // Tags in a comment, a style sheet or a script, or a `>` in a value, nest nothing.
        let quiet = format!("<!--{}--><style>{}</style><a title=\"{}\">x</a>", "<table>".repeat(100), "<table>".repeat(100), "<table>".repeat(100));
        assert!(!too_deep(&quiet));
    }

    /// Found in review: `<` with no name after it, and `<a` inside a `style` left open, were
    /// each read to the end of the message, a megabyte of them for minutes.
    #[test]
    fn a_megabyte_of_stray_angle_brackets_is_read_once() {
        // The work counted: the bytes looked through, held in proportion to the message.
        for html in stray_angle_brackets() {
            mailcraft_model::work::linear(html.len(), || {
                assert!(!too_deep(&html));
                let _ = flattened(&html);
            });
        }
        // What the tags are is as before.
        let mut seen = Vec::new();
        tags("<p>a < b <i>c</i><style>x<y</style><script>if (a</b>) {}</script><b>", |name, end, _| {
            seen.push(format!("{}{name}", if end { "/" } else { "" }));
            true
        });
        assert_eq!(seen, ["p", "i", "/i", "style", "/style", "script", "/script", "b"]);
    }

    #[test]
    fn flat_html_keeps_words_links_and_lines() {
        let flat =
            flattened(r#"<table><tr><td>One<td><b>Two</b></tr><tr><td><a href="h">Three</a></table><!-- <p>no --><script>if (a<b) x()</script>"#);
        assert_eq!(flat, r#"<br> One <b>Two</b><br> <a href="h">Three</a><br><!-- <p>no --><script>if (a<b) x()</script>"#);
    }

    /// The deepest tables nest one in another in `html`, as [`tables`] reads them.
    fn deepest(html: &str) -> usize {
        tables(html).iter().map(|t| t.depth + 1).max().unwrap_or(0)
    }

    /// A megabyte of paragraphs in tables left open one in another, forty or three hundred deep,
    /// of one cell each (as a newsletter's copy for Outlook leaves its wrappers open), and the
    /// same paragraphs with no table around them.
    fn paragraphs_in_tables(deep: usize) -> (String, String) {
        let flat = "<p>c</p>".repeat(1_000_000 / 8);
        (format!("{}{flat}", "<table><tr><td>".repeat(deep)), flat)
    }

    /// Gap 4: a megabyte of paragraphs in forty tables left open took nearly two minutes to read
    /// as text in a test build (a hundred times the paragraphs alone), the text converter copying
    /// each line once for each table around it, padded out to the cell's width; past four dozen,
    /// the message was read flat, its headings and lists gone. The tables that only wrap what they hold are read as blocks: its
    /// time is that of the paragraphs alone, about, however deep they nest. Timed against the
    /// same paragraphs read in the same test, so that a busy machine slows both.
    #[test]
    fn paragraphs_deep_in_tables_read_as_quick_as_paragraphs() {
        let time = |html: &str| {
            let started = std::time::Instant::now();
            let text = crate::html::html_to_text(html);
            (started.elapsed(), text)
        };
        for deep in [40, 300] {
            let (nested, flat) = paragraphs_in_tables(deep);
            let (flat_time, flat_text) = time(&flat);
            let (nested_time, nested_text) = time(&nested);
            assert_eq!(nested_text, flat_text, "{deep}");
            assert!(nested_time < flat_time * 4 + std::time::Duration::from_millis(200), "{deep}: {nested_time:?} for {flat_time:?}");
        }
    }

    /// What the text converter is given: a message whose tables are few and shallow as it came;
    /// one nesting them deep with the tables that only wrap made blocks, what hides a cell kept,
    /// and of those with columns, at most [`MAX_KEPT`] one in another, the outermost, holding at
    /// most [`KEPT_WORK`] times the message.
    #[test]
    fn the_converter_is_given_few_tables_one_in_another() {
        let row = "<table><tr><td>Mug</td><td>2</td></tr></table>";
        let newsletter = format!("{}{row}{}", "<table><tr><td>".repeat(6), "</td></tr></table>".repeat(6));
        assert!(matches!(for_converter(&newsletter), Cow::Borrowed(_)));
        // Thirty wrappers around it: only its own table is left, a row to a line.
        let wrapped = format!("{}<h1>Order</h1>{row}{}", "<table><tr><td>".repeat(30), "</td></tr></table>".repeat(30));
        let given = for_converter(&wrapped);
        assert_eq!(deepest(&given), 1, "{given}");
        assert!(given.contains("<h1>Order</h1>"));
        assert_eq!(crate::html::html_to_text(&wrapped), "# Order\n\nMug 2");
        // What hides a cell, or a table, hides it as a block; its columns' sizes go.
        let hidden = format!(
            r#"{}<table style="display:none"><tr><td>Hidden table</td></tr></table><table><colgroup><col width="5"></colgroup><tr><td hidden>Hidden cell</td></tr></table>Shown"#,
            "<table><tr><td>".repeat(20)
        );
        let given = for_converter(&hidden);
        assert!(given.ends_with(r#"<div style="display:none">Hidden table</div><div hidden>Hidden cell</div>Shown"#), "{given}");
        assert!(crate::html::html_to_rich(&hidden).iter().flatten().all(|s| !s.text.contains("Hidden table")));
        // Columns in columns, three hundred deep, in a long message: the outermost dozen stay
        // tables.
        let column = "<table><tr><td>Side</td><td>";
        let columns = format!("{}deep{}{}", column.repeat(300), "</td></tr></table>".repeat(300), "<p>Words</p>".repeat(10_000));
        let given = for_converter(&columns);
        assert_eq!(deepest(&given), MAX_KEPT, "{}", &given[..200]);
        assert!(given.starts_with(&format!("{}Side", column.repeat(MAX_KEPT))), "{}", &given[..400]);
        // Columns that hold the whole message, again and again: as many as it holds twice.
        let (nested, _) = paragraphs_in_tables(0);
        let held = format!("{}{nested}", "<table><tr><td>x</td><td>".repeat(10));
        assert_eq!(deepest(&for_converter(&held)), KEPT_WORK);
        // Cells never closed, each made a box in the last, by the thousand: flat.
        let cells = format!("{}<table><tr>{}", "<table><tr><td>".repeat(20), "<td>c".repeat(5_000));
        assert!(!for_converter(&cells).contains("<div"));
    }

    /// Elements of any kind one in another by the thousand are read flat (gap 4: a hundred
    /// thousand spans left open in Outlook's copy, each closing tag after them closing nothing,
    /// took minutes to read once the copy was read as deep as it goes); elements a closing tag
    /// around them ends, or that end themselves, nest nothing. Read flat, words' marks nest no
    /// more than [`MAX_MARKS`] deep, and a closing one with none of its kind open goes; the line
    /// breaks of tags with nothing between them are one.
    #[test]
    fn elements_by_the_thousand_are_read_flat() {
        let spans = format!("{}{}Words", "<span>".repeat(100_000), "</b>".repeat(100_000));
        assert!(elements_too_deep(&spans));
        let flat = for_converter(&spans);
        assert_eq!(flat, "Words");
        for sloppy in ["<div><font>x</div>", "<p>x", "<li>x", "<td>x", "<br>x", "<span>x</span>"] {
            assert!(!elements_too_deep(&sloppy.repeat(5_000)), "{sloppy}");
        }
        assert!(elements_too_deep(&"<font>".repeat(MAX_ELEMENTS + 1)));
        assert!(!elements_too_deep(&"<font>".repeat(MAX_ELEMENTS)));
        let marks = flattened(&format!("{}x{}", "<b>".repeat(100), "</i></b>".repeat(100)));
        assert_eq!(marks, format!("{}x{}", "<b>".repeat(MAX_MARKS), "</b>".repeat(MAX_MARKS)));
        let tables = flattened(&format!("{}Deep{}", "<table><tr><td>".repeat(1_000), "</td></tr></table>".repeat(1_000)));
        assert_eq!(tables.split_whitespace().collect::<Vec<_>>(), ["<br>", "Deep", "<br>"]);
    }
}
