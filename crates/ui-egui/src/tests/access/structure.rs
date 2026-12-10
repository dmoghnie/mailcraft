//! What a screen reader is told a message's text is made of (gap 7): its headings with their
//! levels, its lists and their items, its tables' rows and cells, and its links.

use std::collections::HashMap;

use egui::accesskit::{Node, NodeId, Role};

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// A message with a heading, a list, a table of values and a link.
const HTML: &str = "<html><body><h2>Plans for the show</h2><p>What we need:</p>\
    <ul><li>Frames</li><li>Labels</li></ul>\
    <table border=1><tr><td>Room</td><td>Works</td></tr><tr><td>North</td><td>12</td></tr></table>\
    <p>Details are <a href=\"https://gallery.example/show\">on the site</a>.</p></body></html>";

/// The nodes of the frame's update, by id, and the message's text's document.
fn read(out: &egui::FullOutput) -> (HashMap<NodeId, Node>, NodeId) {
    let u = out.platform_output.accesskit_update.as_ref().expect("AccessKit is on");
    let nodes: HashMap<NodeId, Node> = u.nodes.iter().cloned().collect();
    let doc = nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Document && n.label() == Some("Message text"))
        .map(|(id, _)| *id)
        .expect("the message's text is a document");
    (nodes, doc)
}

/// The nodes under `id`, depth first, each with its depth under it.
fn under(nodes: &HashMap<NodeId, Node>, id: NodeId) -> Vec<(usize, NodeId)> {
    let mut out = Vec::new();
    let mut stack = vec![(0usize, id)];
    while let Some((depth, at)) = stack.pop() {
        if depth > 0 {
            out.push((depth, at));
        }
        let Some(n) = nodes.get(&at) else { continue };
        stack.extend(n.children().iter().rev().map(|c| (depth + 1, *c)));
    }
    out
}

/// The text of the text runs under `id`, in order.
fn text_of(nodes: &HashMap<NodeId, Node>, id: NodeId) -> String {
    under(nodes, id).iter().filter_map(|(_, c)| nodes.get(c)).filter(|n| n.role() == Role::TextRun).filter_map(Node::value).collect()
}

/// The open message's text tells a screen reader what it's made of: its heading as a heading
/// of level 2, its list of two items, its table's two rows of two cells each (with their row and
/// column), and its link with where it goes, each with its words under it, inside the document.
/// They were all lines of text alike, a screen reader unable to go from heading to heading.
#[test]
fn a_message_tells_its_headings_lists_tables_and_links() {
    let (mut a, _) = app("access-structure");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    sized_frame(&ctx, &mut a, SIZE, vec![]);
    let key = a.session.list.first().map(|m| m.key.clone()).expect("the sample has mail");
    a.session.open_message(&key);
    let raw = format!("From: Sam <sam@studio.example>\r\nSubject: Plans\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{HTML}\r\n");
    a.session.apply(MailEvent::Body { key, raw: raw.into_bytes() });
    for _ in 0..10 {
        sized_frame(&ctx, &mut a, SIZE, vec![]);
    }
    let out = sized_frame(&ctx, &mut a, SIZE, vec![]);
    let (nodes, doc) = read(&out);
    let all = under(&nodes, doc);
    let with =
        |role: Role| -> Vec<NodeId> { all.iter().filter(|(_, id)| nodes.get(id).is_some_and(|n| n.role() == role)).map(|(_, id)| *id).collect() };

    let headings = with(Role::Heading);
    assert_eq!(headings.len(), 1, "one heading");
    let heading = &nodes[&headings[0]];
    assert_eq!(heading.level(), Some(2), "read as a heading of level 2");
    assert_eq!(text_of(&nodes, headings[0]).trim(), "Plans for the show");

    let lists = with(Role::List);
    assert_eq!(lists.len(), 1, "one list");
    let items: Vec<NodeId> = nodes[&lists[0]].children().iter().copied().filter(|c| nodes[c].role() == Role::ListItem).collect();
    assert_eq!(items.len(), 2, "its two items, under it");
    assert!(text_of(&nodes, items[0]).contains("Frames") && text_of(&nodes, items[1]).contains("Labels"));
    assert_eq!(nodes[&items[1]].position_in_set(), Some(2));
    assert_eq!(nodes[&items[1]].size_of_set(), Some(2));

    let tables = with(Role::Table);
    assert_eq!(tables.len(), 1, "one table");
    let table = &nodes[&tables[0]];
    assert_eq!((table.row_count(), table.column_count()), (Some(2), Some(2)));
    let rows: Vec<NodeId> = table.children().to_vec();
    assert_eq!(rows.iter().map(|r| nodes[r].role()).collect::<Vec<_>>(), [Role::Row, Role::Row], "its rows, under it");
    let cells: Vec<&Node> = rows.iter().flat_map(|r| nodes[r].children()).map(|c| &nodes[c]).collect();
    assert_eq!(cells.len(), 4, "two cells in each row");
    assert!(cells.iter().all(|c| c.role() == Role::Cell));
    let places: Vec<(Option<usize>, Option<usize>)> = cells.iter().map(|c| (c.row_index(), c.column_index())).collect();
    assert_eq!(places, [(Some(0), Some(0)), (Some(0), Some(1)), (Some(1), Some(0)), (Some(1), Some(1))]);
    let second_row: Vec<String> = nodes[&rows[1]].children().iter().map(|c| text_of(&nodes, *c).trim().to_string()).collect();
    assert_eq!(second_row, ["North", "12"]);

    let links = with(Role::Link);
    assert_eq!(links.len(), 1, "one link");
    assert_eq!(nodes[&links[0]].url(), Some("https://gallery.example/show"));
    assert_eq!(text_of(&nodes, links[0]), "on the site");
    let paragraph = all.iter().find(|(_, id)| nodes[id].role() == Role::Paragraph && nodes[id].children().contains(&links[0]));
    assert!(paragraph.is_some(), "the link is in its paragraph");

    // Still one text, in reading order, for a reader going by line, word and letter.
    let text = text_of(&nodes, doc);
    let order = ["Plans for the show", "What we need:", "Frames", "Labels", "Room", "Works", "North", "12", "Details are", "on the site"];
    let mut from = 0;
    for part in order {
        let at = text.get(from..).and_then(|t| t.find(part)).unwrap_or_else(|| panic!("{part:?} after the one before it in {text:?}"));
        from += at + part.len();
    }
    // As a screen reader reads it, the document with the keyboard: still one text, by line, word
    // and letter, through the nodes it's in.
    let ask = Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Focus,
        target_node: doc,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    });
    sized_frame(&ctx, &mut a, SIZE, vec![ask]);
    sized_frame(&ctx, &mut a, SIZE, vec![]);
    let out = sized_frame(&ctx, &mut a, SIZE, vec![]);
    let tree = accesskit_consumer::Tree::new(out.platform_output.accesskit_update.clone().expect("AccessKit is on"), true);
    let state = tree.state();
    let focus = state.focus().expect("the document has the keyboard");
    assert_eq!(focus.role(), Role::Document);
    let read = focus.document_range().text();
    assert!(read.contains("Plans for the show") && read.contains("North") && read.contains("on the site"), "{read:?}");
}

/// A picture in a link (a newsletter's banner or button) is read as a link, with where it goes
/// and the picture's description as its name, where it is in the text. It was an image with no
/// name and no address, drawn outside the document: a screen reader couldn't tell it was a link.
#[test]
fn a_linked_picture_is_read_as_a_link_where_it_is() {
    let (mut a, _) = app("access-linked-picture");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    sized_frame(&ctx, &mut a, SIZE, vec![]);
    let key = a.session.list.first().map(|m| m.key.clone()).expect("the sample has mail");
    a.session.open_message(&key);
    let png = mailcraft_engine::model::encoding::base64::encode(&crate::tests::pictures::png(240, 120));
    let html = format!(
        "<html><body><p>This week only:</p>\
         <p><a href=\"https://shop.example/sale\"><img src=\"data:image/png;base64,{png}\" alt=\"Winter sale\" width=\"240\" height=\"120\"></a></p>\
         <p>See you there.</p></body></html>"
    );
    let raw = format!("From: Sam <sam@studio.example>\r\nSubject: Sale\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n");
    a.session.apply(MailEvent::Body { key, raw: raw.into_bytes() });
    for _ in 0..10 {
        sized_frame(&ctx, &mut a, SIZE, vec![]);
    }
    let mut found = None;
    for _ in 0..30 {
        let out = sized_frame(&ctx, &mut a, SIZE, vec![]);
        let (nodes, doc) = read(&out);
        let link = under(&nodes, doc).into_iter().map(|(_, id)| id).find(|id| nodes[id].url() == Some("https://shop.example/sale"));
        if let Some(link) = link {
            found = Some((nodes, doc, link));
            break;
        }
    }
    let (nodes, doc, link) = found.expect("the picture's link is in the document");
    assert_eq!(nodes[&link].role(), Role::Link);
    assert_eq!(nodes[&link].label(), Some("Winter sale"), "named by the picture's description");
    // Between the lines before and after it.
    let order: Vec<NodeId> = under(&nodes, doc).into_iter().map(|(_, id)| id).collect();
    let at = |words: &str| {
        order.iter().position(|id| nodes[id].role() == Role::Paragraph && text_of(&nodes, *id).contains(words)).expect("the line is in the document")
    };
    let link_at = order.iter().position(|id| *id == link).unwrap_or(usize::MAX);
    assert!(at("This week only") < link_at && link_at < at("See you there"), "in its place in the text");
}
