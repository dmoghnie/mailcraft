//! Outlook's copy nested ever deeper by what its comments leave open: read in time, as the
//! message came when it's nested past what's read.

use super::*;

/// 100 KB of tables left open in Outlook's copy: in one comment; one in each comment (ghost
/// tables), or two; two with a style sheet left open; and after a first comment thirty deep.
fn tables_left_open() -> [String; 5] {
    let sized = |unit: &str| unit.repeat(100_000 / unit.len());
    let ghost = sized("<!--[if mso]><table><tr><td><![endif]--><div>c</div>");
    [
        format!("<!--[if mso]>{}Deep<![endif]-->Tail", sized("<table><tr><td>")),
        format!("<!--[if mso]>{}<![endif]-->{ghost}", "<table><tr><td>".repeat(30)),
        sized("<!--[if mso]><table><tr><td><table><tr><td><![endif]--><div>c</div>"),
        sized("<!--[if mso]><table><tr><td><table><tr><td><style><![endif]--><div>c</div>"),
        ghost,
    ]
}

/// A box left open in a comment only Outlook reads, then a paragraph: 400 KB of them.
const BOX_LEFT_OPEN: &str = "<!--[if mso]><div><![endif]--><p>c</p>";

fn boxes_left_open() -> String {
    BOX_LEFT_OPEN.repeat(400_000 / BOX_LEFT_OPEN.len())
}

/// How long those take to read: `cargo test --release -p mailcraft-mime --lib
/// how_long_deep_copies_take -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement: run in release"]
fn how_long_deep_copies_take() {
    for html in tables_left_open().iter().chain([&boxes_left_open()]) {
        let started = std::time::Instant::now();
        let _ = message(html);
        println!("MEASURE {} KB of {:?}: {} ms", html.len() / 1024, &html[..60], started.elapsed().as_millis());
    }
}

/// Found in review: tables left open in Outlook's copy, past the depth to which they're opened,
/// gave each new cell in place of the deepest one open, thousands of cells two hundred
/// elements deep, and a megabyte took twenty seconds to read; ghost tables left open each in a
/// comment of its own, every one in the last one's cell, six. Then, read as blocks past a few
/// tables, they flattened the tables of messages that nest no deeper than a browser shows. Then
/// a copy nested past 256 elements, or more than two dozen tables, was read as the message came,
/// without Outlook's copy (gap 4). It's read, as deep as it goes, in time.
#[test]
fn tables_left_open_are_read_in_time() {
    // The work counted: the bytes looked through, held in proportion to the message.
    for html in &tables_left_open() {
        let (ready, p) = work::linear(html.len(), || (crate::layout::ready(html, &outlook_copy(html)).copy, message(html)));
        assert!(ready, "{}", &html[..60]);
        let last = if html.ends_with("Tail") { "Tail" } else { "c" };
        let (shown, text) = (shown(&p), p.text);
        assert!(shown.ends_with(last) && text.trim_end().ends_with(last), "{}: {:?}", &html[..60], &text[text.len().saturating_sub(40)..]);
        // What only Outlook is given, in the innermost cell, as Outlook shows it.
        assert_eq!(shown.contains("Deep"), html.ends_with("Tail"), "{shown:?}");
    }
    // Nested more than two dozen tables deep: Outlook's copy, its tables read as tables (found in
    // review: written two dozen tables deep, a long copy took a second and a half to show; gap 4:
    // one nesting more was read as the message came, without its copy).
    let html = format!(
        "<!--[if mso]><table><tr><td><![endif]-->{}<p>One</p><b>Two</td><td>Three<div>Four</td></tr><tr><td>Five",
        "<table><tr><td>".repeat(30)
    );
    let ready = crate::layout::ready(&html, &outlook_copy(&html));
    assert!(ready.copy, "{}", ready.shown);
    let p = work::linear(html.len(), || message(&html));
    assert!(shown(&p).split('|').any(|l| l.contains("One") && l.contains("Three")), "{:?}", shown(&p));
    assert!(p.text.lines().any(|l| l.contains("One") && l.contains("Three")), "{:?}", p.text);
}

/// Found in review: past four of Outlook's tables, each in the last one's cell, the next was read
/// as blocks: a newsletter's two columns, in a ghost table in five ghost wrappers, came out one
/// under the other; and past two dozen tables of any kind, a table of values in a message with a
/// style sheet or something hidden from Outlook read a cell to a line. Neither is capped now. And
/// past a dozen tables in Outlook's copy, a table of values read a cell to a line: an order's, in
/// eleven layout tables in Outlook's ghost table; then one whose items each had their picture and
/// name in a table of their own, and totals with a table in a cell; then, the outermost tables
/// made blocks, a table of columns or of values around a deeper one lost its columns; and, told
/// apart by what their cells held, a receipt with no headings whose items each had their name in
/// a table of their own, labels each in a table, and values that are only signs. Only Outlook's
/// own tables, and those that say they lay the message out, are blocks; a copy nesting more than
/// two dozen tables isn't read.
#[test]
fn tables_nested_as_newsletters_nest_them_stay_tables() {
    let wrapper = r#"<!--[if mso | IE]><table role="presentation" width="600"><tr><td><![endif]-->"#;
    let closer = "<!--[if mso | IE]></td></tr></table><![endif]-->";
    let columns = r#"<!--[if mso | IE]><table role="presentation"><tr><td width="300"><![endif]--><div style="display:inline-block;width:300px">Left text</div><!--[if mso | IE]></td><td width="300"><![endif]--><div style="display:inline-block;width:300px">Right text</div><!--[if mso | IE]></td></tr></table><![endif]-->"#;
    let p = message(&format!("{}{columns}{}", wrapper.repeat(5), closer.repeat(5)));
    assert!(shown(&p).split('|').any(|l| l.contains("Left text") && l.contains("Right text")), "{:?}", shown(&p));
    let data = "<table><tr><th>Item</th><th>Qty</th></tr><tr><td>Mug</td><td>2</td></tr><tr><td>Tea</td><td>1</td></tr></table>";
    let nest = format!("{}{data}{}", "<table><tr><td>".repeat(25), "</td></tr></table>".repeat(25));
    for head in ["<style>p{color:red}</style>", r#"<span style="mso-hide:all">h</span>"#] {
        let p = message(&format!("{head}{nest}"));
        assert!(shown(&p).split('|').any(|l| l.contains("Mug") && l.contains('2')), "{head}: {:?}", shown(&p));
        assert!(p.text.lines().any(|l| l.contains("Mug") && l.contains('2')), "{head}: {:?}", p.text);
    }
    let ghost = r#"<!--[if mso]><table role="presentation" width="600"><tr><td><![endif]-->"#;
    let ghost_end = "<!--[if mso]></td></tr></table><![endif]-->";
    for n in [11, 12, 22, 23, 30] {
        for table in [r#"<table role="presentation"><tr><td>"#, "<table><tr><td>"] {
            let p = message(&format!("{ghost}{}{data}{}{ghost_end}", table.repeat(n), "</td></tr></table>".repeat(n)));
            assert!(shown(&p).split('|').any(|l| l.contains("Mug") && l.contains('2')), "{n} {table}: {:?}", shown(&p));
            assert_eq!(p.text, "Item Qty\nMug  2\nTea  1", "{n} {table}");
        }
    }
    let order = r#"<table><tr><td>Item</td><td>Qty</td><td>Price</td></tr><tr><td><table><tr><td><img src="https://shop.example/mug.png"></td><td>Blue mug</td></tr></table></td><td>2</td><td>$18.00</td></tr><tr><td><table><tr><td><img src="https://shop.example/tea.png"></td><td>Green tea</td></tr></table></td><td>1</td><td>$6.50</td></tr></table>"#;
    let totals = "<table><tr><td>Subtotal</td><td>$24.50</td></tr><tr><td>Shipping</td><td><table><tr><td>Standard</td><td>$4.00</td></tr></table></td></tr><tr><td>Total</td><td>$28.50</td></tr></table>";
    for (values, row) in [(order, ["Blue mug", "$18.00"]), (totals, ["Shipping", "$4.00"])] {
        // Its text as without Outlook's copy, a row to a line, at any depth (found in review: in
        // any message with Outlook's tables, a table with one in a cell read a cell to a line).
        let text = message(values).text;
        assert!(text.lines().any(|l| l.contains(row[0]) && l.contains(row[1])), "{text:?}");
        for n in [0, 11, 12, 13, 20, 22, 23, 30] {
            let p = message(&format!("{ghost}{}{values}{}{ghost_end}", "<table><tr><td>".repeat(n), "</td></tr></table>".repeat(n)));
            assert!(shown(&p).split('|').any(|l| l.contains(row[0]) && l.contains(row[1])), "{n}: {:?}", shown(&p));
            assert_eq!(p.text, text, "{n}");
        }
    }
    // Any other table reads as it would without Outlook's copy, whatever its cells hold.
    let receipt = r#"<table><tr><td><table><tr><td><img src="https://shop.example/m.jpg" width="40"></td><td>Blue mug</td></tr></table></td><td>$18.00</td></tr><tr><td><table><tr><td><img src="https://shop.example/t.jpg" width="40"></td><td>Green tea</td></tr></table></td><td>$6.50</td></tr></table>"#;
    let labels = "<table><tr><td><table><tr><td>Subtotal</td></tr></table></td><td>$24.50</td></tr><tr><td><table><tr><td>Total</td></tr></table></td><td>$28.50</td></tr></table>";
    let wrapped = "<table><tr><td><table><tr><td>Blue mug</td></tr></table></td><td><table><tr><td>$18.00</td></tr></table></td></tr></table>";
    let signs = "<table><tr><td>$</td><td>&mdash;</td></tr><tr><td>x</td><td>+</td></tr></table>";
    let columns = "<table><tr><td><table><tr><td>Left column</td></tr></table></td><td>&nbsp;</td><td><table><tr><td>Right column</td></tr></table></td></tr></table>";
    // A table that says it lays the message out, inside a table of values, stays a table too.
    let presented = r#"<table><tr><th>Item</th><th>Qty</th><th>Price</th></tr><tr><td><table role="presentation"><tr><td><img alt="Mug picture" src="https://shop.example/m.jpg"></td><td>Blue mug</td></tr></table></td><td>2</td><td>$18.00</td></tr></table>"#;
    for (values, row) in [
        (receipt, ["Blue mug", "$18.00"]),
        (labels, ["Subtotal", "$24.50"]),
        (wrapped, ["Blue mug", "$18.00"]),
        (signs, ["$", "\u{2014}"]),
        (columns, ["Left", "Right"]),
        (presented, ["Blue mug", "$18.00"]),
    ] {
        let text = message(values).text;
        assert!(text.lines().any(|l| l.contains(row[0]) && l.contains(row[1])), "{text:?}");
        assert_eq!(message(&format!("{ghost}{values}{ghost_end}")).text, text, "{values}");
    }
    // A table of columns, or of values, around one nested two dozen deep keeps its columns where
    // it's shown; in its text, the columns of one that lays the message out are read one after
    // the other, as in any copy of Outlook's.
    let deep = |inner: &str| format!("{}{inner}{}", "<table><tr><td>".repeat(25), "</td></tr></table>".repeat(25));
    let beside = format!(
        r#"<table role="presentation"><tr><td width="300">{}</td><td width="300"><table><tr><td><p>Right column words</p></td></tr></table></td></tr></table>"#,
        deep("<p>Left column words</p>")
    );
    let around = format!(
        "<table><tr><th>Item</th><th>Note</th></tr><tr><td>Mug</td><td>Blue</td></tr><tr><td>Tea</td><td>{}</td></tr></table>",
        deep("Green")
    );
    for (html, row, text) in [
        (beside, ["Left column words", "Right column words"], "Left column words\n\nRight column words".to_string()),
        (around.clone(), ["Mug", "Blue"], message(&around).text),
    ] {
        let p = message(&format!("{ghost}{html}{ghost_end}"));
        assert!(shown(&p).split('|').any(|l| l.contains(row[0]) && l.contains(row[1])), "{:?}", shown(&p));
        assert_eq!(p.text, text);
    }
}

/// Found in review: boxes each left open in a comment only Outlook reads were each in the last,
/// a hundred thousand deep, and a megabyte of them took six seconds to read, four two minutes, as
/// long as a message nested that deep (which a browser shows): twice the time Outlook's copy
/// was read as it came, once for what's shown and once for its text. Then a copy whose comments
/// left elements open past 256 was read as the message came, without Outlook's copy (gap 4).
/// It's read, as deep as it goes, in time.
#[test]
fn boxes_left_open_are_read_in_time() {
    let html = boxes_left_open();
    let copy = outlook_copy(&html);
    assert!(copy.nests && !copy.tables);
    assert!(crate::layout::ready(&html, &copy).copy);
    // The work counted: the bytes looked through, held in proportion to the message.
    let p = work::linear(html.len(), || message(&html));
    assert_eq!(p.text.lines().filter(|l| *l == "c").count(), html.len() / BOX_LEFT_OPEN.len(), "{:?}", &p.text[..40]);
    // Comments that leave nothing open, nest nothing deep, are read as they came.
    for html in ["<!--[if mso]><div><p>x</p></div><![endif]-->", "<!--[if mso]>&amp; x<![endif]-->", "<!--[if mso]><br><img src=a><![endif]-->"] {
        assert!(!outlook_copy(html).nests, "{html}");
    }
    assert!(outlook_copy(&format!("<!--[if mso]>{}{}<![endif]-->", "<div>".repeat(40), "</div>".repeat(40))).nests);
}

/// A newsletter as the programs that write them nest one, `sections` deep: each section a box
/// of the column's width with a table of one cell in it, Outlook given a ghost table around it
/// all, and its two columns, in the innermost, as a ghost table of two cells (boxes side by side
/// for the others), a button under them; and a line only the others are given.
fn newsletter(sections: usize) -> String {
    let ghost = r#"<!--[if mso | IE]><table align="center" border="0" cellpadding="0" cellspacing="0" class="" style="width:600px;" width="600"><tr><td style="line-height:0px;font-size:0px;mso-line-height-rule:exactly;"><![endif]-->"#;
    let ghost_end = "<!--[if mso | IE]></td></tr></table><![endif]-->";
    let section = r#"<div style="margin:0px auto;max-width:600px;"><table align="center" border="0" cellpadding="0" cellspacing="0" role="presentation" style="width:100%;"><tbody><tr><td style="direction:ltr;font-size:0px;padding:4px 0;text-align:center;">"#;
    let section_end = "</td></tr></tbody></table></div>";
    let columns = r#"<!--[if mso | IE]><table role="presentation" border="0" cellpadding="0" cellspacing="0"><tr><td style="vertical-align:top;width:300px;"><![endif]--><div class="column" style="display:inline-block;width:300px"><p>Left column words</p></div><!--[if mso | IE]></td><td style="vertical-align:top;width:300px;"><![endif]--><div class="column" style="display:inline-block;width:300px"><p>Right column words</p></div><!--[if mso | IE]></td></tr></table><![endif]-->"#;
    let mut html = String::from(r#"<html><head><style>.column p { margin: 0; font-family: Arial }</style></head><body><div class="body">"#);
    html.push_str(ghost);
    for i in 0..sections {
        html.push_str(section);
        html.push_str(&format!("<p>Section {i}</p>"));
    }
    html.push_str(columns);
    html.push_str(
        r#"<p>The deepest words</p><a href="https://shop.studio.example/sale" style="background:#d6336c;padding:8px 16px">Shop the sale</a>"#,
    );
    html.push_str(&section_end.repeat(sections));
    html.push_str(ghost_end);
    html.push_str("<!--[if !mso]><!--><p>For browsers only</p><!--<![endif]--></div></body></html>");
    html
}

/// Gap 4: a newsletter whose copy for Outlook nested more than two dozen tables, or its elements
/// more than 256 deep, was read as it gives other programs, not as Outlook. Thirty tables deep,
/// or sixty (three hundred elements), its copy for Outlook is read: its two columns side by side
/// where it's shown, all its words in its text, the line only the others are given left out.
#[test]
fn a_newsletter_thirty_tables_deep_is_read_as_outlook_reads_it() {
    for sections in [28, 60] {
        let html = newsletter(sections);
        let copy = outlook_copy(&html);
        assert!(copy.tables);
        assert!(crate::layout::ready(&html, &copy).copy, "{sections}");
        let p = message(&html);
        let shown = shown(&p);
        let beside = shown.split('|').any(|l| l.contains("Left column words") && l.contains("Right column words"));
        assert!(beside, "{sections}: {shown:?}");
        let last = format!("Section {}", sections - 1);
        for words in ["Section 0", &last, "Left column words", "Right column words", "The deepest words", "Shop the sale"] {
            assert!(p.text.contains(words) && shown.contains(words), "{sections} {words}: {:?}", p.text);
        }
        assert!(!p.text.contains("For browsers only") && !shown.contains("For browsers only"), "{:?}", p.text);
    }
}

/// A megabyte of hostile nesting in Outlook's copy: tables three hundred deep, again and again;
/// tables left open three hundred deep around paragraphs; and a hundred thousand elements left
/// open in a cell, each closing tag after them closing nothing.
fn hostile_nesting() -> [String; 3] {
    let sized = |unit: &str| unit.repeat(1_000_000 / unit.len());
    let nest = format!("{}w{}", "<table><tr><td>".repeat(300), "</td></tr></table>".repeat(300));
    [
        format!("<!--[if mso]>{}<![endif]-->Tail", sized(&nest)),
        format!("<!--[if mso]>{}<![endif]-->{}Tail", "<table><tr><td>".repeat(300), sized("<p>w</p>")),
        format!("<!--[if mso]><table><tr><td>{}{}<![endif]-->Tail", "<span>".repeat(100_000), "</b>".repeat(100_000)),
    ]
}

/// Gap 4: Outlook's copy was read into a tree no more than 256 elements deep, nor two dozen
/// tables, so that hostile mail stayed quick; past those, the message was read as it came. The
/// tree goes as deep as the message now, with nothing done once for each element around another
/// (its elements written out and let go of one after another, a closing tag's element found
/// without looking down those open), and the text converter is given few tables one in another:
/// a megabyte of hostile nesting reads Outlook's copy in under half what the same megabyte
/// without tables takes to read whole, and the whole message in a few times that, timed in the
/// same test so that a busy machine slows both. The cap that's left bounds time and memory: the
/// 200,000 elements read ([`crate::layout`]'s): that many, each in the last, read in less time
/// than as many side by side (about half a second in a test build), timed in the same test too.
#[test]
fn a_megabyte_of_hostile_nesting_reads_outlooks_copy_in_time() {
    let time = |f: &dyn Fn()| {
        let started = std::time::Instant::now();
        f();
        started.elapsed()
    };
    let flat = format!("<!--[if mso]><p>x</p><![endif]-->{}Tail", "<p>w</p>".repeat(1_000_000 / 8));
    let flat_time = time(&|| {
        let _ = message(&flat);
    });
    for html in hostile_nesting() {
        let copy = outlook_copy(&html);
        let read = time(&|| assert!(crate::layout::ready(&html, &copy).copy, "{}", &html[..60]));
        // Under half what the whole flat megabyte takes (about a fifth, unhurried): measured
        // against it rather than the clock, so that a busy machine slows both.
        assert!(read < flat_time / 2, "{}: {read:?} for {flat_time:?}", &html[..60]);
        let whole = time(&|| assert!(message(&html).text.trim_end().ends_with("Tail"), "{}", &html[..60]));
        assert!(whole < flat_time * 5, "{}: {whole:?} for {flat_time:?}", &html[..60]);
    }
    // As many elements as are read, each in the last: the cap bounds the tree's time too, to a
    // few times what as many side by side take (unhurried, less than them), timed here so that
    // a busy machine slows both.
    let most = format!("<!--[if mso]><table><tr><td>{}<![endif]-->Tail", "<span>x".repeat(199_990));
    let side_by_side = format!("<!--[if mso]><table><tr><td>{}<![endif]-->Tail", "<span>x</span>".repeat(199_990));
    let (copy, flat_copy) = (outlook_copy(&most), outlook_copy(&side_by_side));
    let flat_read = time(&|| assert!(crate::layout::ready(&side_by_side, &flat_copy).copy));
    let read = time(&|| assert!(crate::layout::ready(&most, &copy).copy));
    assert!(read < flat_read * 3, "{read:?} for {flat_read:?}");
}
