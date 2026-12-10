//! What a screen reader is sent: a guard on every AccessKit update egui produces.
//!
//! AccessKit's contract is that an update's focus is one of its nodes, and the consumer behind
//! the Windows, macOS and Linux adapters treats a breach as fatal: it panics on the UI thread,
//! which closes the window (on Windows: "Focused ID … is not in the node list"). egui can send an
//! update that drops the focused widget's node, when the widget holding the keyboard isn't drawn
//! that frame. The guard points such an update's focus at the root, so the reader starts from the
//! top of the window instead of MailCraft closing (WordCraft #2726 found it).

/// Whether a screen reader (or another assistive technology) is reading the window this frame:
/// egui builds the tree it reads only once one has asked for it.
pub(crate) fn screen_reader(ctx: &egui::Context) -> bool {
    ctx.has_accesskit_node(egui::accesskit_root_id())
}

/// What was said last ([`announce`]): its number, its words, whether it's urgent, and when.
#[derive(Clone, Default)]
struct Said {
    n: u64,
    words: String,
    urgent: bool,
    at: f64,
}

/// Where [`Said`] is kept, between frames.
const SAID: &str = "a11y said";

/// How long what's said stays in the tree, for a reader to find again.
const SAID_SECS: f64 = 5.0;

/// Say `words` to a screen reader without moving the keyboard (issue #175): what a command did
/// that nothing where the keyboard is shows (a notice, a setting switched with a key, bold
/// switched while typing). `urgent` interrupts what it's saying (a failure). Said by
/// [`said`] in the frame, as a live region is.
pub(crate) fn announce(ctx: &egui::Context, words: impl Into<String>, urgent: bool) {
    let id = egui::Id::unique(SAID);
    let at = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        let n = d.get_temp::<Said>(id).map_or(0, |s| s.n.wrapping_add(1));
        d.insert_temp(id, Said { n, words: words.into(), urgent, at });
    });
}

/// What was said last, in this frame's tree while it's fresh: a live region a screen reader says
/// as it comes. A node of its own each time, so the same words said again are said again.
pub(crate) fn said(ctx: &egui::Context) {
    let id = egui::Id::unique(SAID);
    let Some(s) = ctx.data(|d| d.get_temp::<Said>(id)) else { return };
    if ctx.input(|i| i.time) - s.at > SAID_SECS {
        return;
    }
    ctx.accesskit_node_builder(id.with(s.n), |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_label(s.words);
        node.set_live(if s.urgent { egui::accesskit::Live::Assertive } else { egui::accesskit::Live::Polite });
    });
}

/// The guard, as an egui plugin: it sees each frame's output before the adapter does.
pub(crate) struct FocusGuard;

impl egui::plugin::Plugin for FocusGuard {
    fn debug_name(&self) -> &'static str {
        "a11y focus guard"
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        let id = documents_id(ctx);
        let documents = ctx.data_mut(|d| d.remove_temp::<Documents>(id)).unwrap_or_default();
        if let Some(update) = &mut output.platform_output.accesskit_update {
            adopt(update, &documents);
            guard_update(update);
        }
    }
}

/// The documents of a frame and the labels to put under each ([`put_under`]).
type Documents = Vec<(egui::accesskit::NodeId, Vec<egui::accesskit::NodeId>)>;

/// Where a window's [`Documents`] are kept for the frame.
fn documents_id(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique("a11y documents").with(ctx.viewport_id())
}

/// Have `labels` put under the document `doc` in this frame's tree, in this order ([`adopt`]):
/// a message's text drawn in runs, read as one text.
pub(crate) fn put_under(ctx: &egui::Context, doc: egui::accesskit::NodeId, labels: Vec<egui::accesskit::NodeId>) {
    let id = documents_id(ctx);
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Documents>(id).push((doc, labels)));
}

/// Put each document's labels under it (in the order given), out from under the nodes egui hung
/// them from: a screen reader reads a document's text as that of the text runs under it, and
/// egui makes a widget the child of the part of the window it's drawn in. A label the update
/// doesn't hold stays out; a node keeps one parent (the last document to name it). One pass over
/// the update whatever the number of documents: a message's text hands over one for each of its
/// lines, lists, tables, rows and cells, and the update holds every node of the window.
pub(crate) fn adopt(update: &mut egui::accesskit::TreeUpdate, documents: &[(egui::accesskit::NodeId, Vec<egui::accesskit::NodeId>)]) {
    use std::collections::{HashMap, HashSet};
    let held: HashSet<egui::accesskit::NodeId> = update.nodes.iter().map(|(id, _)| *id).collect();
    let documents = || documents.iter().filter(|(doc, _)| held.contains(doc));
    let mut owner: HashMap<egui::accesskit::NodeId, egui::accesskit::NodeId> = HashMap::new();
    for (doc, labels) in documents() {
        owner.extend(labels.iter().filter(|l| held.contains(*l) && *l != doc).map(|l| (*l, *doc)));
    }
    let mut under: HashMap<egui::accesskit::NodeId, Vec<egui::accesskit::NodeId>> = HashMap::new();
    for (doc, labels) in documents() {
        under.insert(*doc, labels.iter().filter(|l| owner.get(*l) == Some(doc)).copied().collect());
    }
    for (id, node) in &mut update.nodes {
        if let Some(labels) = under.remove(id) {
            node.set_children(labels);
        } else if node.children().iter().any(|c| owner.contains_key(c)) {
            let kept: Vec<egui::accesskit::NodeId> = node.children().iter().filter(|c| !owner.contains_key(*c)).copied().collect();
            node.set_children(kept);
        }
    }
}

/// Point the focus at the root when this update's nodes don't include it.
pub(crate) fn guard_update(update: &mut egui::accesskit::TreeUpdate) {
    if update.nodes.iter().any(|(id, _)| *id == update.focus) {
        return;
    }
    if let Some(root) = update.tree.as_ref().map(|t| t.root) {
        update.focus = root;
    }
}

#[cfg(test)]
mod tests {
    use egui::accesskit::{self, Node, NodeId, Role, TreeUpdate};

    use super::*;

    fn update(focus: NodeId, kept: NodeId) -> TreeUpdate {
        let root = egui::accesskit_root_id().accesskit_id();
        let mut window = Node::new(Role::Window);
        window.push_child(kept);
        TreeUpdate {
            nodes: vec![(root, window), (kept, Node::new(Role::Button))],
            tree: Some(accesskit::TreeInfo::new(root)),
            tree_id: accesskit::TreeId::ROOT,
            focus,
        }
    }

    /// The consumer the adapters run dies on an update whose focus isn't among its nodes; the
    /// guard moves the focus to the root, and the same update is taken.
    #[test]
    fn a_focus_the_update_does_not_carry_falls_back_to_the_root() {
        let (lost, kept) = (egui::Id::unique("dropped").accesskit_id(), egui::Id::unique("kept").accesskit_id());
        let raw = std::panic::catch_unwind(|| accesskit_consumer::Tree::new(update(lost, kept), true));
        assert!(raw.is_err(), "an update without its focused node breaks the consumer");
        let mut fixed = update(lost, kept);
        guard_update(&mut fixed);
        assert_eq!(fixed.focus, egui::accesskit_root_id().accesskit_id());
        assert!(std::panic::catch_unwind(|| accesskit_consumer::Tree::new(fixed, true)).is_ok(), "the guarded update is taken");
        // A focus the update carries stays where it is.
        let mut fine = update(kept, kept);
        guard_update(&mut fine);
        assert_eq!(fine.focus, kept);
    }

    /// An update of a message's text as the reading pane makes it: under the window, a pane
    /// holding `pairs` lines of `runs` runs each and their document. The documents to adopt: the
    /// document's lines, then each line's runs, as `structure::tell` hands them over.
    fn text(pairs: u64, runs: u64) -> (TreeUpdate, Documents) {
        let id = |n: u64| NodeId(n);
        let (root, pane, doc) = (id(1), id(2), id(3));
        let mut nodes = vec![(root, Node::new(Role::Window))];
        let mut pane_node = Node::new(Role::Pane);
        pane_node.push_child(doc);
        let mut documents = vec![(doc, Vec::new())];
        let mut next = 10;
        for _ in 0..pairs {
            let line = id(next);
            next += 1;
            let mut labels = Vec::new();
            for _ in 0..runs {
                labels.push(id(next));
                pane_node.push_child(id(next));
                nodes.push((id(next), Node::new(Role::Label)));
                next += 1;
            }
            pane_node.push_child(line);
            nodes.push((line, Node::new(Role::Paragraph)));
            if let Some(d) = documents.first_mut() {
                d.1.push(line);
            }
            documents.push((line, labels));
        }
        if let Some(w) = nodes.first_mut() {
            w.1.push_child(pane);
        }
        nodes.push((pane, pane_node));
        nodes.push((doc, Node::new(Role::Document)));
        (TreeUpdate { nodes, tree: Some(accesskit::TreeInfo::new(root)), tree_id: accesskit::TreeId::ROOT, focus: root }, documents)
    }

    /// Each document gets its labels in order, and they leave the node egui hung them from.
    #[test]
    fn documents_take_their_labels_from_where_they_were() {
        let (mut u, documents) = text(3, 2);
        adopt(&mut u, &documents);
        let children = |id: NodeId| u.nodes.iter().find(|(n, _)| *n == id).map(|(_, n)| n.children().to_vec()).unwrap_or_default();
        assert_eq!(children(NodeId(2)), vec![NodeId(3)], "the pane keeps the document alone");
        assert_eq!(children(NodeId(3)), vec![NodeId(10), NodeId(13), NodeId(16)], "the document holds its lines");
        assert_eq!(children(NodeId(13)), vec![NodeId(14), NodeId(15)], "a line holds its runs");
    }

    /// A message of 2,000 lines (each a paragraph of seven runs, under the most laid out whole)
    /// is adopted in time for the frame. Each document rebuilt the set of every node and looked
    /// through every node's children: half a second or more a frame (a release build), the
    /// reading pane frozen at each move of the caret with a screen reader on.
    #[test]
    fn many_documents_are_adopted_in_time_for_the_frame() {
        let (mut u, documents) = text(2_000, 7);
        let started = std::time::Instant::now();
        adopt(&mut u, &documents);
        let took = started.elapsed();
        assert!(took.as_millis() < 1_000, "{took:?}");
        let held = u.nodes.iter().find(|(n, _)| *n == NodeId(3)).map_or(0, |(_, n)| n.children().len());
        assert_eq!(held, 2_000, "every line under the document");
    }
}
