//! What a message's text is made of, told to a screen reader: its headings (with their level, so
//! that it can go from heading to heading), its lists and their items, and its tables' rows and
//! cells, as WordCraft tells its page's. The text is laid out in runs ([`super::Run`]); as they're
//! laid out, the reading pane notes where each line, table, row and cell starts ([`line`],
//! [`table`], [`row`], [`cell`], [`table_end`]), and the document a screen reader reads
//! ([`super::reader`]) gets a node for each, with the runs put under them. A link is a run of its
//! own, read as a link; a picture in a link is noted where it's drawn among the runs ([`widget`]).

use mailcraft_engine::mime;

use super::*;

/// What a line of formatted text is, as the text converter wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// Text, `indent` spaces in (a list item's next line is further in than its bullet).
    Paragraph { indent: u16 },
    /// A heading of this level (`1` for `<h1>` … `6`).
    Heading(u8),
    /// A list's item: a bullet's (`• `) or a number's (`1. `), `indent` spaces in.
    Item { ordered: bool, indent: u16 },
}

/// The most digits a list item's number is read as having.
const MAX_NUMBER: usize = 9;

impl Line {
    /// What the line of `spans` is.
    pub(crate) fn of(spans: &[mime::Span]) -> Line {
        let heading = spans.iter().map(|s| s.heading).max().unwrap_or(0);
        if heading > 0 {
            return Line::Heading(heading.min(6));
        }
        let first = spans.first().map_or("", |s| s.text.as_str());
        let rest = first.trim_start_matches(' ');
        let indent = u16::try_from(first.len() - rest.len()).unwrap_or(u16::MAX);
        if rest.starts_with("• ") {
            return Line::Item { ordered: false, indent };
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=MAX_NUMBER).contains(&digits) && rest.get(digits..).is_some_and(|r| r.starts_with(". ")) {
            return Line::Item { ordered: true, indent };
        }
        Line::Paragraph { indent }
    }
}

/// Where something starts among the runs: noted as they're laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Line(Line),
    /// A table of `rows` rows, `columns` columns at most across one.
    Table {
        rows: u32,
        columns: u32,
    },
    Row,
    /// A cell `span` columns wide.
    Cell {
        span: u16,
    },
    TableEnd,
    /// A widget drawn among the runs, read where it is: a picture in a link.
    Widget(egui::Id),
}

/// Notes `e` before the runs to come, when a screen reader reads the text.
fn note(st: &mut UiState, e: Event) {
    if let Some((_, d)) = &mut st.text_selection.cur
        && d.document.is_some()
    {
        let at = d.runs.len();
        d.events.push((at, e));
    }
}

/// The runs that follow are line `l`'s.
pub(crate) fn line(st: &mut UiState, l: Line) {
    note(st, Event::Line(l));
}

/// Table `t` starts: its rows follow, then [`table_end`].
pub(crate) fn table(st: &mut UiState, t: &mime::layout::Table) {
    let rows = u32::try_from(t.rows.len()).unwrap_or(u32::MAX);
    let across = |r: &Vec<mime::layout::Cell>| r.iter().map(|c| u32::from(c.span.max(1))).fold(0u32, u32::saturating_add);
    let columns = t.rows.iter().map(across).max().unwrap_or(0);
    note(st, Event::Table { rows, columns });
}

/// A row of the table starts.
pub(crate) fn row(st: &mut UiState) {
    note(st, Event::Row);
}

/// A cell of the row starts, `span` columns wide.
pub(crate) fn cell(st: &mut UiState, span: u16) {
    note(st, Event::Cell { span });
}

/// The table ends.
pub(crate) fn table_end(st: &mut UiState) {
    note(st, Event::TableEnd);
}

/// Widget `id` is drawn here among the runs (a picture in a link): read in its place in the text.
pub(crate) fn widget(st: &mut UiState, id: egui::Id) {
    note(st, Event::Widget(id));
}

/// What a node of the text's structure is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Paragraph,
    Heading(u8),
    List { ordered: bool, indent: u16 },
    Item { indent: u16 },
    Table { rows: u32, columns: u32 },
    Row { index: u32 },
    Cell { row: u32, column: u32, span: u16 },
}

impl Role {
    /// Text and what holds it: what a table, a row or a cell ends.
    fn block(self) -> bool {
        matches!(self, Role::Paragraph | Role::Heading(_) | Role::List { .. } | Role::Item { .. })
    }

    /// A table laid out for its looks, not one of values: a row or a column alone (a message's
    /// frame, a banner, a button). Its rows and cells aren't told, only what they hold.
    fn for_looks(self) -> bool {
        matches!(self, Role::Table { rows, columns } if rows < 2 || columns < 2)
    }
}

/// What a node holds: another node, a run (by its place among the runs), or a widget drawn among
/// them ([`widget`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Child {
    Node(usize),
    Run(usize),
    Widget(egui::Id),
}

#[derive(Debug)]
pub(super) struct Node {
    pub(super) role: Role,
    pub(super) children: Vec<Child>,
    /// A run or a widget is under it, somewhere: one without is left out (laid out unseen, or
    /// empty).
    pub(super) text: bool,
}

/// The text's structure: its nodes, and what's at its top (under the document).
#[derive(Debug, Default)]
pub(super) struct Tree {
    pub(super) nodes: Vec<Node>,
    pub(super) top: Vec<Child>,
}

/// The tree being built: the nodes open, innermost last, and the row and column next in each
/// table open.
#[derive(Default)]
struct Builder {
    tree: Tree,
    open: Vec<usize>,
    tables: Vec<(u32, u32)>,
}

impl Builder {
    fn top(&self) -> Option<Role> {
        self.open.last().and_then(|i| self.tree.nodes.get(*i)).map(|n| n.role)
    }

    fn add(&mut self, c: Child) {
        match self.open.last().and_then(|i| self.tree.nodes.get_mut(*i)) {
            Some(n) => n.children.push(c),
            None => self.tree.top.push(c),
        }
    }

    fn start(&mut self, role: Role) {
        let i = self.tree.nodes.len();
        self.add(Child::Node(i));
        self.tree.nodes.push(Node { role, children: Vec::new(), text: false });
        self.open.push(i);
    }

    fn end_while(&mut self, mut f: impl FnMut(Role) -> bool) {
        while self.top().is_some_and(&mut f) {
            self.open.pop();
        }
    }

    /// What's read is added: a run, or a widget.
    fn content(&mut self, c: Child) {
        self.add(c);
        for i in &self.open {
            if let Some(n) = self.tree.nodes.get_mut(*i) {
                n.text = true;
            }
        }
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Line(Line::Heading(level)) => {
                self.end_while(Role::block);
                self.start(Role::Heading(level));
            }
            Event::Line(Line::Paragraph { indent }) => {
                self.end_while(|r| matches!(r, Role::Paragraph | Role::Heading(_)));
                // Further in than an item's bullet: more of the item.
                if matches!(self.top(), Some(Role::Item { indent: i }) if indent > i) {
                    return;
                }
                self.end_while(Role::block);
                self.start(Role::Paragraph);
            }
            Event::Line(Line::Item { ordered, indent }) => self.item(ordered, indent),
            Event::Table { rows, columns } => {
                self.end_while(Role::block);
                self.start(Role::Table { rows, columns });
                self.tables.push((0, 0));
            }
            Event::Row => {
                let Some((row, column)) = self.tables.last_mut() else { return };
                let index = *row;
                (*row, *column) = (row.saturating_add(1), 0);
                self.end_while(|r| !matches!(r, Role::Table { .. }));
                self.start(Role::Row { index });
            }
            Event::Cell { span } => {
                let Some((row, column)) = self.tables.last_mut() else { return };
                let (at, index) = (row.saturating_sub(1), *column);
                *column = column.saturating_add(u32::from(span.max(1)));
                self.end_while(|r| !matches!(r, Role::Table { .. } | Role::Row { .. }));
                self.start(Role::Cell { row: at, column: index, span });
            }
            Event::TableEnd => {
                if self.tables.pop().is_none() {
                    return;
                }
                self.end_while(|r| !matches!(r, Role::Table { .. }));
                self.open.pop();
            }
            Event::Widget(id) => self.content(Child::Widget(id)),
        }
    }

    /// A list's item, `indent` spaces in: in the list open at that indent (of its kind), else in
    /// a new one (inside the item before, when it's further in than that one).
    fn item(&mut self, ordered: bool, indent: u16) {
        self.end_while(|r| matches!(r, Role::Paragraph | Role::Heading(_)));
        self.end_while(|r| match r {
            Role::Item { indent: i } => i >= indent,
            Role::List { ordered: o, indent: i } => i > indent || (i == indent && o != ordered),
            _ => false,
        });
        if self.top() != Some(Role::List { ordered, indent }) {
            self.start(Role::List { ordered, indent });
        }
        self.start(Role::Item { indent });
    }
}

/// The structure of `runs` runs, from what was noted among them.
pub(super) fn build(events: &[(usize, Event)], runs: usize) -> Tree {
    let mut b = Builder::default();
    let mut events = events.iter().peekable();
    for r in 0..=runs {
        while let Some((_, e)) = events.next_if(|(at, _)| *at <= r) {
            b.event(*e);
        }
        if r < runs {
            b.content(Child::Run(r));
        }
    }
    b.tree
}

/// How deep the nodes told go (tables in tables, lists in lists): deeper, the runs they hold are
/// told in the node above.
const MAX_DEPTH: usize = 48;

/// The pairs of a parent and its children to put under it ([`crate::a11y::put_under`]), parents
/// before their children: `doc`'s first, then each node's of `tree`, made in this frame's tree
/// with an id of `doc`'s. `run`: a run's node.
pub(super) fn tell(ctx: &egui::Context, doc: egui::Id, tree: &Tree, run: &dyn Fn(usize) -> Option<egui::Id>) {
    let mut pairs = vec![(doc.accesskit_id(), Vec::new())];
    let top = Teller { ctx, doc, tree, run }.place(&tree.top, doc, false, 0, &mut pairs);
    if let Some(first) = pairs.first_mut() {
        first.1 = top;
    }
    for (parent, children) in pairs {
        crate::a11y::put_under(ctx, parent, children);
    }
}

struct Teller<'a> {
    ctx: &'a egui::Context,
    doc: egui::Id,
    tree: &'a Tree,
    run: &'a dyn Fn(usize) -> Option<egui::Id>,
}

type Pairs = Vec<(egui::accesskit::NodeId, Vec<egui::accesskit::NodeId>)>;

impl Teller<'_> {
    /// The nodes `children` are told as under `parent`: `looks`, in a table for its looks (whose
    /// rows and cells are left out, what they hold put in their place).
    fn place(&self, children: &[Child], parent: egui::Id, looks: bool, depth: usize, pairs: &mut Pairs) -> Vec<egui::accesskit::NodeId> {
        let items = children.iter().filter(|c| matches!(c, Child::Node(i) if self.kept(*i, looks))).count();
        let mut out = Vec::with_capacity(children.len());
        let mut item = 0;
        for c in children {
            let i = match c {
                Child::Run(r) => {
                    out.extend((self.run)(*r).map(|id| id.accesskit_id()));
                    continue;
                }
                Child::Widget(id) => {
                    out.push(id.accesskit_id());
                    continue;
                }
                Child::Node(i) => *i,
            };
            let Some(n) = self.tree.nodes.get(i) else { continue };
            if !self.kept(i, looks) {
                continue;
            }
            if depth >= MAX_DEPTH {
                out.extend(self.runs_under(&n.children));
                continue;
            }
            let looks = (looks && matches!(n.role, Role::Row { .. } | Role::Cell { .. })) || n.role.for_looks();
            if looks {
                out.extend(self.place(&n.children, parent, looks, depth + 1, pairs));
                continue;
            }
            let id = self.doc.with(("text-structure", i));
            self.ctx.register_accesskit_parent(id, parent);
            let set = matches!(n.role, Role::Item { .. }).then(|| (item, items));
            item += usize::from(set.is_some());
            if self.ctx.accesskit_node_builder(id, |node| describe(node, n.role, set)).is_none() {
                out.extend(self.runs_under(&n.children));
                continue;
            }
            let slot = pairs.len();
            pairs.push((id.accesskit_id(), Vec::new()));
            let under = self.place(&n.children, id, false, depth + 1, pairs);
            if let Some(p) = pairs.get_mut(slot) {
                p.1 = under;
            }
            out.push(id.accesskit_id());
        }
        out
    }

    /// The runs and widgets under `children`, in order, without the nodes they're in (too deep to
    /// tell).
    fn runs_under(&self, children: &[Child]) -> Vec<egui::accesskit::NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<Child> = children.iter().rev().copied().collect();
        while let Some(c) = stack.pop() {
            match c {
                Child::Run(r) => out.extend((self.run)(r).map(|id| id.accesskit_id())),
                Child::Widget(id) => out.push(id.accesskit_id()),
                Child::Node(i) => stack.extend(self.tree.nodes.get(i).into_iter().flat_map(|n| n.children.iter().rev().copied())),
            }
        }
        out
    }

    /// Whether node `i` is told: it holds text, or it's a row or a cell of a table that does (a
    /// cell left empty keeps its column).
    fn kept(&self, i: usize, looks: bool) -> bool {
        self.tree.nodes.get(i).is_some_and(|n| n.text || (!looks && matches!(n.role, Role::Row { .. } | Role::Cell { .. })))
    }
}

/// A node of `role`: `set`, an item's place in its list and the list's items.
fn describe(node: &mut egui::accesskit::Node, role: Role, set: Option<(usize, usize)>) {
    use egui::accesskit::Role as R;
    let count = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
    match role {
        Role::Paragraph => node.set_role(R::Paragraph),
        Role::Heading(level) => {
            node.set_role(R::Heading);
            node.set_level(usize::from(level));
        }
        Role::List { .. } => node.set_role(R::List),
        Role::Item { .. } => {
            node.set_role(R::ListItem);
            if let Some((at, of)) = set {
                node.set_position_in_set(at.saturating_add(1));
                node.set_size_of_set(of);
            }
        }
        Role::Table { rows, columns } => {
            node.set_role(R::Table);
            node.set_row_count(count(rows));
            node.set_column_count(count(columns));
        }
        Role::Row { index } => {
            node.set_role(R::Row);
            node.set_row_index(count(index));
        }
        Role::Cell { row, column, span } => {
            node.set_role(R::Cell);
            node.set_row_index(count(row));
            node.set_column_index(count(column));
            if span > 1 {
                node.set_column_span(usize::from(span));
            }
        }
    }
}

#[cfg(test)]
mod tests;
