//! Every decision waiting for the person, gathered once (fork issue 185): each change MailCraft's
//! AI proposes, the chat shown's too; each chat that waits and isn't read yet; each open loop
//! handed to the person; and each command or proposal an outside AI agent asks, a proposal put
//! off with Later among them. One row for each, named by what's underneath it
//! ([`DecisionId`]: the proposal's chat and call, or the ask's ticket), so a decision two places
//! tell of is counted once: a loop whose message waits is its chat's proposal. The rail, the
//! banner and Activity count these rows ([`count`]), and each row leads to where its decision is
//! made.
//!
//! A row answers only what's answered nowhere else in view: the chat shown's change is decided
//! on its card, an ask in front in its window there, and a proposal in that window once shown
//! (a row gives no way to allow it unread).

use std::collections::BTreeSet;

use mailcraft_engine::loops::LoopState;
use mailcraft_engine::{DecidedAlone, ReviewItem, ReviewOrigin, Session};

use super::listed;
use super::selection::Segment;
use crate::UiState;
use crate::panes::assistant::turns;

/// A decision waiting, by what's underneath it: the same on every surface, whatever order it's
/// listed in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DecisionId {
    /// A change a chat proposes, by chat and call.
    Call { chat: String, call: String },
    /// A chat that waits, not read yet.
    Chat(String),
    /// An open loop handed to the person, or whose message's chat isn't listed.
    Loop(String),
    /// A command or a proposal an outside AI agent asks, by its ticket.
    Ticket(u64),
    /// A proposal put off that ended unanswered, by its id: told of, never counted.
    Ended(String),
}

/// An agent's ask as Waiting for you shows it.
#[derive(Clone, Copy)]
pub(super) struct Ticket {
    pub(super) ticket: u64,
    /// It may be allowed always.
    pub(super) always: bool,
    /// It's read in full in the asking window before it's answered: brought there, not
    /// answered here.
    pub(super) there: bool,
    /// A proposal (the agent doesn't wait on it): shown in the asking window to be answered,
    /// never allowed from its row.
    pub(super) proposal: bool,
    /// Put off with Later.
    pub(super) later: bool,
    /// In front in the asking window now: its buttons are there.
    pub(super) front: bool,
}

/// How what waits is answered.
pub(super) enum By {
    /// A change another chat proposes, by its call; `alone`: why it's decided on its own, as
    /// the engine says (none: it may be ticked with others).
    Call { call: String, alone: Option<DecidedAlone> },
    /// A change the chat shown proposes: decided on its card, which this leads to.
    Card { call: String },
    /// A chat waiting on the person, not read yet, or a loop's message: opened, it says what.
    Open,
    /// An open loop handed to the person: shown in Open loops.
    Loop(String),
    /// What an agent asks, by its ticket.
    Ticket(Ticket),
    /// A proposal put off that expired, or (`withdrawn`) that its agent took back.
    Ended { id: String, withdrawn: bool },
}

/// Something waiting for the person: which decision it is, the chat it's in (by id and title;
/// none, an agent's or a loop's), what it is, what it's about in words (where it came from; an
/// agent's, what it touches), how it's answered, and which kind it is.
pub(super) struct Item {
    pub(super) id: DecisionId,
    pub(super) chat: Option<(String, String)>,
    pub(super) what: String,
    pub(super) about: Vec<String>,
    pub(super) by: By,
    pub(super) kind: Segment,
}

impl Item {
    /// Whether it still waits (a proposal that ended unanswered is only told of).
    pub(super) fn live(&self) -> bool {
        !matches!(self.by, By::Ended { .. })
    }

    /// Whether it's the chat shown's own.
    pub(super) fn here(&self) -> bool {
        matches!(self.by, By::Card { .. })
    }
}

/// Where a proposal came from, said under it: the automation or open loop that made it, and the
/// mail that started its run.
fn came_from(item: &ReviewItem) -> Vec<String> {
    let mut about = Vec::new();
    match (&item.automation, item.origin) {
        (_, ReviewOrigin::Loop) => about.push(tl!("Open loop").to_string()),
        (Some(name), _) => about.push(tf!("Automation “{name}”", name = name)),
        (None, _) => {}
    }
    if let Some(from) = item.from_mail.as_deref().filter(|f| !f.is_empty()) {
        about.push(tf!("Started by mail from {sender}", sender = from));
    }
    if item.to_outsiders == Some(true) {
        about.push(tl!("To people not on the arriving message").to_string());
    }
    about
}

/// What outside AI agents ask: their proposals (`proposals`), or the commands they wait on.
fn asks(st: &UiState, proposals: bool) -> Vec<Item> {
    let front = st.agents.in_front();
    let mut out = Vec::new();
    for ask in st.agents.asks.iter().filter(|a| a.origin.proposal.is_some() == proposals) {
        let what = if proposals {
            tf!("An AI agent proposes: {command}", command = tl!(ask.label))
        } else {
            tf!("An AI agent wants to: {command}", command = tl!(ask.label))
        };
        let ticket = Ticket {
            ticket: ask.ticket,
            always: ask.offers_always(),
            there: ask.read_there(),
            proposal: proposals,
            later: ask.later,
            front: front == Some(ask.ticket),
        };
        // What it's about, then how it came: the name its app gives itself (its own say), and
        // that arriving mail woke it, as the asking window says them.
        let about = ask.about.iter().cloned().chain(crate::app::asked_how(&ask.origin)).collect();
        out.push(Item { id: DecisionId::Ticket(ask.ticket), chat: None, what, about, by: By::Ticket(ticket), kind: Segment::Agents });
    }
    out
}

/// What waits, the most pressing first: the commands outside AI agents wait on, every chat's
/// changes (`shown`'s as links to its cards), the chats not read yet, the loops handed to the
/// person, then the agents' proposals (nobody waits on those).
pub(super) fn waiting(s: &Session, st: &UiState, shown: Option<&str>) -> Vec<Item> {
    // What an agent waits on comes first: its ten minutes run, and the narrow pane's banner
    // shows only the first few rows.
    let mut out = asks(st, false);
    let review = &st.assistant.review;
    for i in &review.items {
        // An agent proposed is said by its name here: its card says the rest.
        let agent = s.ai.assistant.chat(&i.chat).and_then(|c| c.proposed_agent(&i.call)).map(|p| turns::agent_card::title(&p));
        let line = || if i.what.is_empty() { turns::tool_title(&i.tool).to_string() } else { crate::i18n::line(i.line.as_ref(), &i.what) };
        let what = agent.unwrap_or_else(line);
        // The chat shown's is decided on its card. A loop's message is approved on its card,
        // read in full with whom it goes to and what may follow it, and so is an agent proposed
        // to be made, read part by part: opened there, never allowed or ticked from here. What else goes on its own (a delete, a command's too) is the engine's to
        // say.
        let by = if Some(i.chat.as_str()) == shown {
            By::Card { call: i.call.clone() }
        } else if listed::sends(i) {
            By::Open
        } else {
            By::Call { call: i.call.clone(), alone: i.alone }
        };
        let kind = if i.origin == ReviewOrigin::Chat { Segment::Chats } else { Segment::Automations };
        let id = DecisionId::Call { chat: i.chat.clone(), call: i.call.clone() };
        out.push(Item { id, chat: Some((i.chat.clone(), i.title.clone())), what, about: came_from(i), by, kind });
    }
    // A chat that waits and couldn't be listed (not read yet): opened, it says what.
    let listed: BTreeSet<&str> = review.items.iter().map(|i| i.chat.as_str()).collect();
    let mut chats: BTreeSet<String> = listed.iter().map(|c| (*c).to_string()).collect();
    for head in s.ai.assistant.heads().filter(|h| Some(h.id.as_str()) != shown && h.waits_on_you == Some(true) && !h.locked) {
        if listed.contains(head.id.as_str()) || s.ai.assistant.chat(&head.id).is_some() {
            continue;
        }
        let kind = if head.automation_origin.is_some() { Segment::Automations } else { Segment::Chats };
        let chat = Some((head.id.clone(), head.title.clone()));
        chats.insert(head.id.clone());
        let id = DecisionId::Chat(head.id.clone());
        out.push(Item { id, chat, what: tl!("Needs your approval").to_string(), about: Vec::new(), by: By::Open, kind });
    }
    // A loop whose message waits is its chat's proposal, counted there: listed on its own only
    // where that chat isn't. One handed to the person has no proposal: it's a row of its own.
    for l in s.loops_needing_you() {
        let what = match &l.state {
            LoopState::AwaitingApproval { chat, .. } if chats.contains(chat) => continue,
            LoopState::AwaitingApproval { .. } => tl!("A message waits for your approval"),
            _ => tl!("An open loop needs you"),
        };
        let id = DecisionId::Loop(l.id.clone());
        out.push(Item {
            id,
            chat: None,
            what: what.to_string(),
            about: vec![l.goal.clone()],
            by: By::Loop(l.id.clone()),
            kind: Segment::Automations,
        });
    }
    out.extend(asks(st, true));
    // A proposal put off that ended unanswered: said so, till it's put away.
    for (id, command, withdrawn) in st.agents.proposals.ended() {
        let label = s.registry().get(command).map_or_else(|| command.to_string(), |c| tl!(c.label).to_string());
        let what = tf!("An AI agent proposes: {command}", command = label);
        let by = By::Ended { id: id.to_string(), withdrawn };
        out.push(Item { id: DecisionId::Ended(id.to_string()), chat: None, what, about: Vec::new(), by, kind: Segment::Agents });
    }
    out
}

/// How many decisions wait for the person, each counted once: the one number the rail, the
/// banner and Activity say.
pub(super) fn live(items: &[Item]) -> usize {
    items.iter().filter(|i| i.live()).map(|i| &i.id).collect::<BTreeSet<_>>().len()
}

/// How many decisions wait for the person, and what the first of them is (an agent's ask it
/// waits on first: its ten minutes run): for Activity.
pub(crate) fn count(s: &Session, st: &UiState) -> (usize, Option<String>) {
    let items = waiting(s, st, None);
    let asked = items.iter().find(|i| matches!(i.by, By::Ticket(Ticket { proposal: false, .. })));
    let first = asked.or_else(|| items.iter().find(|i| i.live())).map(|i| i.what.clone());
    (live(&items), first)
}
