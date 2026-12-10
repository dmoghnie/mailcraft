use super::*;

fn span(text: &str) -> mime::Span {
    mime::Span { text: text.into(), ..Default::default() }
}

/// The tree as text: each node's role and what it holds, runs by their number.
fn shown(tree: &Tree) -> String {
    fn each(tree: &Tree, children: &[Child], out: &mut String) {
        for c in children {
            match c {
                Child::Run(r) => out.push_str(&format!("{r} ")),
                Child::Widget(_) => out.push_str("widget "),
                Child::Node(i) => {
                    let Some(n) = tree.nodes.get(*i) else { continue };
                    out.push_str(&format!("{:?}[ ", n.role));
                    each(tree, &n.children, out);
                    out.push_str("] ");
                }
            }
        }
    }
    let mut out = String::new();
    each(tree, &tree.top, &mut out);
    out.trim_end().to_string()
}

/// A line's kind as the converter writes it: a heading's level, a bullet, a number, the rest.
#[test]
fn a_line_is_read_as_what_the_converter_wrote() {
    let heading = mime::Span { heading: 2, ..span("Plans") };
    assert_eq!(Line::of(&[heading]), Line::Heading(2));
    assert_eq!(Line::of(&[span("• Bread")]), Line::Item { ordered: false, indent: 0 });
    assert_eq!(Line::of(&[span("  • Rye")]), Line::Item { ordered: false, indent: 2 });
    assert_eq!(Line::of(&[span("12. Milk")]), Line::Item { ordered: true, indent: 0 });
    assert_eq!(Line::of(&[span("2024 was a year")]), Line::Paragraph { indent: 0 });
    assert_eq!(Line::of(&[span("1234567890. Too long a number")]), Line::Paragraph { indent: 0 });
    assert_eq!(Line::of(&[span("   more of it")]), Line::Paragraph { indent: 3 });
    assert_eq!(Line::of(&[]), Line::Paragraph { indent: 0 });
    let junk = mime::Span { heading: 200, ..span("") };
    assert_eq!(Line::of(&[junk]), Line::Heading(6), "a level past 6 is 6");
}

/// A heading, a list with an item nested in it, a paragraph after, and a table of two rows: each
/// run in what it's in.
#[test]
fn runs_are_put_in_their_headings_lists_and_tables() {
    use Event as E;
    let item = |indent| E::Line(Line::Item { ordered: false, indent });
    let events = [
        (0, E::Line(Line::Heading(1))),
        (1, item(0)),
        (2, item(2)),
        (3, E::Line(Line::Paragraph { indent: 4 })),
        (4, item(0)),
        (5, E::Line(Line::Paragraph { indent: 0 })),
        (6, E::Table { rows: 2, columns: 2 }),
        (6, E::Row),
        (6, E::Cell { span: 1 }),
        (6, E::Line(Line::Paragraph { indent: 0 })),
        (7, E::Cell { span: 1 }),
        (7, E::Row),
        (7, E::Cell { span: 2 }),
        (7, E::Line(Line::Paragraph { indent: 0 })),
        (8, E::TableEnd),
        (8, E::Line(Line::Paragraph { indent: 0 })),
    ];
    let got = shown(&build(&events, 9));
    assert_eq!(
        got,
        "Heading(1)[ 0 ] \
         List { ordered: false, indent: 0 }[ Item { indent: 0 }[ 1 List { ordered: false, indent: 2 }[ Item { indent: 2 }[ 2 3 ] ] ] \
         Item { indent: 0 }[ 4 ] ] \
         Paragraph[ 5 ] \
         Table { rows: 2, columns: 2 }[ Row { index: 0 }[ Cell { row: 0, column: 0, span: 1 }[ Paragraph[ 6 ] ] \
         Cell { row: 0, column: 1, span: 1 }[ ] ] \
         Row { index: 1 }[ Cell { row: 1, column: 0, span: 2 }[ Paragraph[ 7 ] ] ] ] \
         Paragraph[ 8 ]"
    );
}

/// A numbered list after a bulleted one at the same indent is a list of its own.
#[test]
fn a_numbered_list_after_a_bulleted_one_is_another_list() {
    let events = [
        (0, Event::Line(Line::Item { ordered: false, indent: 0 })),
        (1, Event::Line(Line::Item { ordered: true, indent: 0 })),
        (2, Event::Line(Line::Item { ordered: true, indent: 0 })),
    ];
    assert_eq!(
        shown(&build(&events, 3)),
        "List { ordered: false, indent: 0 }[ Item { indent: 0 }[ 0 ] ] List { ordered: true, indent: 0 }[ Item { indent: 0 }[ 1 ] Item { indent: 0 }[ 2 ] ]"
    );
}

/// What a damaged stream of marks makes is still a tree of every run, in order: rows and cells
/// outside a table, a table never ended, marks past the runs.
#[test]
fn stray_marks_lose_no_run() {
    let events = [
        (0, Event::Row),
        (0, Event::Cell { span: 0 }),
        (0, Event::TableEnd),
        (1, Event::Table { rows: 9, columns: 9 }),
        (1, Event::Cell { span: u16::MAX }),
        (2, Event::Cell { span: u16::MAX }),
        (3, Event::Line(Line::Heading(3))),
        (99, Event::Row),
    ];
    let tree = build(&events, 4);
    let mut runs = Vec::new();
    let mut stack: Vec<Child> = tree.top.iter().rev().copied().collect();
    while let Some(c) = stack.pop() {
        match c {
            Child::Run(r) => runs.push(r),
            Child::Widget(_) => {}
            Child::Node(i) => stack.extend(tree.nodes[i].children.iter().rev().copied()),
        }
    }
    assert_eq!(runs, [0, 1, 2, 3]);
}
