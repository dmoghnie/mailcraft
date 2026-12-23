//! Why a change the model proposes says what it says (fork issue 190): each value it put in the
//! proposal, and where that value is found in the chat before it was proposed. The person's own
//! words come first (they typed it), then what they pointed at, then what the chat's tools gave
//! back (in the message it's in, where that can be told), then what memory gave its model. A
//! value found nowhere is the model's own: its wording where the field is prose (a subject, a
//! text), and otherwise a fact with nothing behind it (an address, an amount, a date), which
//! the card says, so the person checks it.
//!
//! Found means the value's words are there, whole, one after another, whatever their case or
//! accents; an amount is found whatever its digit grouping. It says where a value is, never
//! that it's right, nor that the model took it from there. Read only.

use mailcraft_model::AiRole;
use mailcraft_model::search::fold_all;
use serde::Serialize;
use serde_json::Value;

use super::super::links::{LINK, message_link, message_name};
use super::super::{Chat, ContextItem, Linked};
use crate::Session;
use crate::session::ai::memory::PEOPLE_HEAD;

/// The most values of one proposal that are explained.
pub const WHY_MOST: usize = 24;
/// The most of a value shown, in characters.
const SHOWN_MOST: usize = 120;
/// From this many words on, a value found nowhere is prose: the model's wording.
const PROSE_WORDS: usize = 5;
/// The fields whose value is prose however short.
const PROSE: [&str; 13] =
    ["body", "subject", "text", "title", "note", "notes", "description", "objective", "summary", "content", "instructions", "reason", "script"];
/// The fields that hold addresses, each explained on its own.
const ADDRESSES: [&str; 7] = ["to", "cc", "bcc", "from", "address", "attendees", "email"];
/// The longest value that may be one of a tool's own words (`"high"`, `"drafts"`): lower-case
/// letters alone. Those aren't the chat's facts, and aren't explained.
const KEYWORD_MOST: usize = 16;

/// Where a proposal's value is found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "from", rename_all = "camelCase")]
pub enum FieldFrom {
    /// In what the person typed in this chat (an automation's chat: in its instructions).
    Typed,
    /// In what the person pointed at as they said it: its link, where it's one message.
    Pointed { link: Option<String> },
    /// In what a tool gave back: the tool's call, and the link to what it's in (a message, or
    /// the thing the value names), where that can be told.
    Read { call: Option<String>, link: Option<String> },
    /// In a fact memory gave the chat's model.
    Remembered,
    /// Found nowhere, and prose: the model's own wording.
    Inferred,
    /// Found nowhere, and a fact: nothing the chat holds supports it.
    Unsupported,
}

/// One value of a proposal, and where it's found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FieldWhy {
    /// The field it's in, as the tool names it.
    pub field: String,
    /// The value, cut to its first characters; empty where it names something the chat found
    /// (a message, an event, a person), which its link opens.
    pub value: String,
    #[serde(flatten)]
    pub from: FieldFrom,
}

/// A value of a proposal's input: its field, what it says, and whether it's a number.
struct Leaf {
    field: String,
    value: String,
    number: bool,
}

/// The values of `v`, field `key`'s, added to `out`: a text (each address of a field of
/// addresses), a number, and those of what a list or an object holds, to [`WHY_MOST`].
fn leaves(key: &str, v: &Value, depth: u8, out: &mut Vec<Leaf>) {
    if depth > 3 {
        return;
    }
    match v {
        Value::String(s) if ADDRESSES.contains(&key) => s.split([',', ';']).map(address_in).for_each(|a| add_leaf(key, a, false, out)),
        Value::String(s) => add_leaf(key, s.trim(), false, out),
        Value::Number(n) => add_leaf(key, &n.to_string(), true, out),
        Value::Array(items) => items.iter().for_each(|i| leaves(key, i, depth.saturating_add(1), out)),
        Value::Object(map) => map.iter().for_each(|(k, i)| leaves(k, i, depth.saturating_add(1), out)),
        Value::Bool(_) | Value::Null => {}
    }
}

/// Field `key`'s `value` added to `out`, while there's room and it says something.
fn add_leaf(key: &str, value: &str, number: bool, out: &mut Vec<Leaf>) {
    if out.len() < WHY_MOST && !value.is_empty() {
        out.push(Leaf { field: key.to_string(), value: value.to_string(), number });
    }
}

/// The address in `part` of a list of them: what's between angle brackets, or all of it.
fn address_in(part: &str) -> &str {
    let part = part.trim();
    match part.rsplit_once('<') {
        Some((_, rest)) => rest.trim_end_matches('>').trim(),
        None => part,
    }
}

/// Whether `value` may be one of a tool's own words rather than something the chat holds.
fn keyword(value: &str) -> bool {
    value.len() <= KEYWORD_MOST && value.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Whether folded text `hay` (words split by single spaces) has the folded words `needle`, one
/// after another, whole: beginning a word and ending one.
fn has_whole(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let bytes = hay.as_bytes();
    hay.match_indices(needle).any(|(at, found)| {
        let end = at.saturating_add(found.len());
        let begins = at.checked_sub(1).is_none_or(|before| bytes.get(before) == Some(&b' '));
        begins && bytes.get(end).is_none_or(|after| *after == b' ')
    })
}

/// Whether folded text `hay` has the amount `n` as one of its words, whatever its digit
/// grouping (`1,200.00` is 1200).
fn has_number(hay: &str, n: f64) -> bool {
    hay.split(' ')
        .filter(|w| w.as_bytes().first().is_some_and(u8::is_ascii_digit))
        .any(|w| w.replace(',', "").parse::<f64>().is_ok_and(|x| (x - n).abs() < 1e-9))
}

/// A value looked for: its words folded, and its amount when it's a number.
struct Sought {
    folded: String,
    number: Option<f64>,
}

impl Sought {
    fn of(leaf: &Leaf) -> Sought {
        Sought { folded: fold_all(&leaf.value), number: leaf.number.then(|| leaf.value.parse::<f64>().ok()).flatten() }
    }

    /// Whether folded text `hay` has it.
    fn within(&self, hay: &str) -> bool {
        has_whole(hay, &self.folded) || self.number.is_some_and(|n| has_number(hay, n))
    }
}

/// What a chat held before a proposal, folded to be looked through.
#[derive(Default)]
struct Held<'a> {
    typed: Vec<String>,
    /// What was pointed at, with its items.
    pointed: Vec<(String, &'a [ContextItem])>,
    /// What each tool gave back: folded, the call it answers, and as it came.
    read: Vec<(String, &'a str, &'a str)>,
    remembered: Vec<String>,
}

impl Chat {
    /// What proposal `call` was called with: a script's own input, or the model's call's.
    pub fn proposed_input(&self, call: &str) -> Option<&Value> {
        let run = self.run(call)?;
        if !run.input.is_null() {
            return Some(&run.input);
        }
        self.turns.iter().flat_map(|t| &t.turn.calls).find(|c| c.id == call).map(|c| &c.input)
    }

    /// The turn that proposed `call` (a script's: the turn that called the script): what came
    /// before it is what the proposal could draw on. Past the last when it isn't found.
    fn proposed_at(&self, call: &str) -> usize {
        let own = self.run(call).and_then(|r| r.part_of.as_deref()).unwrap_or(call);
        let at = self.turns.iter().position(|t| t.turn.role == AiRole::Assistant && t.turn.calls.iter().any(|c| c.id == own));
        at.unwrap_or(self.turns.len())
    }

    /// What it held before turn `at`, with `remembered`, what the facts memory gave say.
    fn held_before(&self, at: usize, remembered: &[String]) -> Held<'_> {
        let mut held = Held { remembered: remembered.iter().map(|f| fold_all(f)).collect(), ..Held::default() };
        for t in self.turns.get(..at).unwrap_or(&self.turns).iter().filter(|t| t.turn.role == AiRole::User) {
            if !t.turn.text.trim().is_empty() {
                held.typed.push(fold_all(&t.turn.text));
            }
            // The facts kept of the people a turn is about follow the mail pointed at: memory's.
            let (pointed, people) = t.context_text.rsplit_once(PEOPLE_HEAD).unwrap_or((t.context_text.as_str(), ""));
            if !pointed.trim().is_empty() {
                held.pointed.push((fold_all(pointed), t.context.as_slice()));
            }
            if !people.is_empty() {
                held.remembered.push(fold_all(people));
            }
            for r in t.turn.results.iter().filter(|r| !r.error) {
                held.read.push((fold_all(&r.content), r.id.as_str(), r.content.as_str()));
            }
        }
        held
    }

    /// The message of those call `call` read that `sought` is in, as a link: its only one, or
    /// the one whose part of what the tool gave back (from its name to the next message's) has
    /// it. None where that can't be told.
    fn read_in(&self, call: &str, content: &str, sought: &Sought) -> Option<String> {
        let run = self.run(call)?;
        if let [only] = run.messages.as_slice() {
            return Some(message_link(only));
        }
        let mut marks: Vec<(usize, &str)> =
            run.messages.iter().filter_map(|id| content.find(message_name(id).as_str()).map(|at| (at, id.as_str()))).collect();
        marks.sort_unstable();
        marks.iter().enumerate().find_map(|(i, (at, id))| {
            let end = marks.get(i.saturating_add(1)).map_or(content.len(), |(next, _)| *next);
            let part = content.get(*at..end)?;
            sought.within(&fold_all(part)).then(|| message_link(id))
        })
    }

    /// Where `leaf` is found in `held`, or what it is when it's found nowhere.
    fn found_in(&self, leaf: &Leaf, held: &Held<'_>) -> FieldFrom {
        // Something the chat found, named as its tools name it: what the change is made to.
        if let Some(linked) = self.linked(&leaf.value) {
            let (link, call) = match &linked {
                Linked::Message(key) => {
                    let id = key.to_id();
                    (message_link(&id), self.runs.iter().find(|r| r.messages.contains(&id)).map(|r| r.call.clone()))
                }
                Linked::Found(found) => {
                    (format!("{LINK}{}", found.name()), self.runs.iter().find(|r| r.found.contains(found)).map(|r| r.call.clone()))
                }
            };
            return FieldFrom::Read { call, link: Some(link) };
        }
        let sought = Sought::of(leaf);
        if sought.folded.is_empty() {
            return FieldFrom::Inferred;
        }
        if held.typed.iter().any(|t| sought.within(t)) {
            return FieldFrom::Typed;
        }
        if let Some((_, items)) = held.pointed.iter().find(|(text, _)| sought.within(text)) {
            let link = match items {
                [ContextItem::Message { id } | ContextItem::Quote { id, .. }] => Some(message_link(id)),
                _ => None,
            };
            return FieldFrom::Pointed { link };
        }
        if let Some((_, call, content)) = held.read.iter().find(|(text, ..)| sought.within(text)) {
            return FieldFrom::Read { call: Some((*call).to_string()), link: self.read_in(call, content, &sought) };
        }
        if held.remembered.iter().any(|t| sought.within(t)) {
            return FieldFrom::Remembered;
        }
        let prose = PROSE.contains(&leaf.field.as_str()) || leaf.value.split_whitespace().count() >= PROSE_WORDS;
        if prose { FieldFrom::Inferred } else { FieldFrom::Unsupported }
    }

    /// Why proposal `call` says what it says: each value of its input, in the input's order,
    /// with where it's found in what the chat held before it was proposed; `remembered`, what
    /// the facts memory gave its model say. A tool's own words (`"high"`) aren't explained.
    /// None for a call that isn't its.
    pub fn why(&self, call: &str, remembered: &[String]) -> Vec<FieldWhy> {
        let Some(input) = self.proposed_input(call) else { return Vec::new() };
        let mut found = Vec::new();
        leaves("", input, 0, &mut found);
        let held = self.held_before(self.proposed_at(call), remembered);
        found
            .iter()
            .filter(|leaf| leaf.number || !keyword(&leaf.value) || self.linked(&leaf.value).is_some())
            // A file made in the chat, and an account its mail is of, are the chat's own names.
            .filter(|leaf| !self.files.iter().any(|f| f.id == leaf.value) && !self.accounts.contains(&leaf.value))
            .map(|leaf| {
                // Something the chat found is named by its link, not by the name its tools give it.
                let named = self.linked(&leaf.value).is_some();
                let value: String = if named { String::new() } else { leaf.value.chars().take(SHOWN_MOST).collect() };
                FieldWhy { field: leaf.field.clone(), value, from: self.found_in(leaf, &held) }
            })
            .collect()
    }
}

impl Session {
    /// [`Chat::why`] for call `call` of chat `chat`, with the facts memory gave its model for
    /// the reply it's in. None for a chat not read, or a call that isn't its.
    pub fn proposal_why(&self, chat: &str, call: &str) -> Vec<FieldWhy> {
        let Some(chat) = self.ai.assistant.chats.get(chat) else { return Vec::new() };
        chat.why(call, &self.memory_given_texts(chat))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::links::{message_link, message_name};
    use super::super::super::{Chat, ChatTurn, ContextItem, ToolRun};
    use super::{FieldFrom, FieldWhy, Leaf, Sought, address_in, has_number, has_whole, keyword, leaves};
    use mailcraft_model::search::fold_all;
    use mailcraft_model::{AiRole, AiToolCall, AiToolResult, AiTurn};
    use serde_json::{Value, json};

    /// A turn of `role` saying `text`, with the model's `calls` or what the tools gave back.
    fn turn(role: AiRole, text: &str, calls: Vec<AiToolCall>, results: Vec<AiToolResult>) -> ChatTurn {
        ChatTurn {
            turn: AiTurn { role, text: text.into(), calls, results, images: Vec::new(), thoughts: Vec::new() },
            thinking: String::new(),
            context: Vec::new(),
            context_text: String::new(),
            cut: false,
            stopped: false,
            at: 0,
            sources: Vec::new(),
            agent_changed: None,
            memory: Vec::new(),
        }
    }

    fn call(id: &str, name: &str, input: Value) -> AiToolCall {
        AiToolCall { id: id.into(), name: name.into(), input }
    }

    fn gave(id: &str, content: &str) -> AiToolResult {
        AiToolResult { id: id.into(), content: content.into(), error: false }
    }

    /// Call `id` of `tool` as it went, having read `messages`.
    fn run(id: &str, tool: &str, state: &str, messages: &[&str]) -> ToolRun {
        serde_json::from_value(json!({"call": id, "tool": tool, "state": state, "what": tool, "messages": messages})).unwrap()
    }

    /// Where `field`'s `value` is found, of `why`.
    fn from<'a>(why: &'a [FieldWhy], field: &str, value: &str) -> &'a FieldFrom {
        why.iter().find(|w| w.field == field && w.value == value).map(|w| &w.from).unwrap_or_else(|| panic!("{field}: {value} in {why:?}"))
    }

    const POINTED: &str = "sample:1:1:INBOX";
    const READ: &str = "sample:1:2:INBOX";

    /// A chat where the person asked for a reply, pointing at a message, the model read
    /// another, then proposed a message (`w1`) with `input`.
    fn asked_then_proposed(input: Value) -> Chat {
        let mut said = turn(AiRole::User, "Tell Ada that 1,200 is fine, and copy bo@studio.example", Vec::new(), Vec::new());
        said.context = vec![ContextItem::Message { id: POINTED.into() }];
        said.context_text = "The person points at:\n\nFrom: Ada <ada@studio.example>\nSubject: Invoice 42".into();
        Chat {
            id: "c1".into(),
            turns: vec![
                said,
                turn(AiRole::Assistant, "", vec![call("r1", "read_message", json!({"message": "x"}))], Vec::new()),
                turn(AiRole::User, "", Vec::new(), vec![gave("r1", "Pay to IBAN DE00 1234 5678, reference Q-77.")]),
                turn(AiRole::Assistant, "", vec![call("w1", "write_message", input)], Vec::new()),
                // What comes after the proposal couldn't have informed it.
                turn(AiRole::User, "The deadline is 2027-01-05", Vec::new(), Vec::new()),
            ],
            runs: vec![run("r1", "read_message", "ran", &[READ]), run("w1", "write_message", "proposed", &[])],
            ..Chat::default()
        }
    }

    /// Each value of a proposal says where it's found: typed by the person, in what they
    /// pointed at, in a message a tool read (by its link), in memory; and found nowhere, the
    /// model's wording where it's prose, or a fact with nothing behind it.
    #[test]
    fn each_value_of_a_proposal_says_where_it_is_found() {
        let chat = asked_then_proposed(json!({
            "to": "Ada <ada@studio.example>",
            "cc": "bo@studio.example, eve@elsewhere.example",
            "subject": "Re: Invoice 42",
            "body": "Hello Ada, 1,200 is fine. We will pay it this week.",
            "amount": 1200,
            "iban": "DE00 1234 5678",
            "vat": "GB 123 4567",
            "due": "2027-01-05",
            "save": "drafts",
        }));
        let why = chat.why("w1", &["Ada's VAT number is GB 123 4567".to_string()]);
        assert_eq!(*from(&why, "to", "ada@studio.example"), FieldFrom::Pointed { link: Some(message_link(POINTED)) });
        assert_eq!(*from(&why, "cc", "bo@studio.example"), FieldFrom::Typed);
        assert_eq!(*from(&why, "cc", "eve@elsewhere.example"), FieldFrom::Unsupported, "an address from nowhere");
        assert_eq!(*from(&why, "subject", "Re: Invoice 42"), FieldFrom::Inferred, "its own wording");
        assert_eq!(*from(&why, "body", "Hello Ada, 1,200 is fine. We will pay it this week."), FieldFrom::Inferred);
        assert_eq!(*from(&why, "amount", "1200"), FieldFrom::Typed, "typed as 1,200");
        assert_eq!(*from(&why, "iban", "DE00 1234 5678"), FieldFrom::Read { call: Some("r1".into()), link: Some(message_link(READ)) });
        assert_eq!(*from(&why, "vat", "GB 123 4567"), FieldFrom::Remembered);
        // Said only after the proposal: nothing it could draw on had it.
        assert_eq!(*from(&why, "due", "2027-01-05"), FieldFrom::Unsupported);
        assert!(!why.iter().any(|w| w.field == "save"), "a tool's own word isn't explained: {why:?}");
        // Without what memory gave, the VAT number has nothing behind it.
        assert_eq!(*from(&chat.why("w1", &[]), "vat", "GB 123 4567"), FieldFrom::Unsupported);
        assert!(chat.why("no-such-call", &[]).is_empty());
    }

    /// A value found in what a search gave back is in the message whose part of it has it; a
    /// message the proposal names is the one the chat found; a script's proposal is explained
    /// by what the script called it with.
    #[test]
    fn a_value_from_a_search_is_in_the_message_that_has_it() {
        let (a, b) = ("sample:1:7:INBOX", "sample:1:8:INBOX");
        let found = format!(
            "[{{\"id\":\"{}\",\"subject\":\"Quote\",\"total\":\"450\"}},{{\"id\":\"{}\",\"subject\":\"Order\",\"total\":\"980\"}}]",
            message_name(a),
            message_name(b)
        );
        let input = json!({"reply_to": message_name(b), "total": "980", "body": "Thank you for the order."});
        let chat = Chat {
            id: "c1".into(),
            turns: vec![
                turn(AiRole::User, "Answer the order", Vec::new(), Vec::new()),
                turn(AiRole::Assistant, "", vec![call("s1", "find_messages", json!({"query": "order"}))], Vec::new()),
                turn(AiRole::User, "", Vec::new(), vec![gave("s1", &found)]),
                turn(AiRole::Assistant, "", vec![call("k1", "run_script", json!({"script": "write()"}))], Vec::new()),
            ],
            runs: vec![run("s1", "find_messages", "ran", &[a, b]), {
                let mut part = run("p1", "write_message", "proposed", &[]);
                part.part_of = Some("k1".into());
                part.input = input.clone();
                part
            }],
            ..Chat::default()
        };
        assert_eq!(chat.proposed_input("p1"), Some(&input));
        let why = chat.why("p1", &[]);
        assert_eq!(*from(&why, "total", "980"), FieldFrom::Read { call: Some("s1".into()), link: Some(message_link(b)) });
        assert_eq!(*from(&why, "reply_to", ""), FieldFrom::Read { call: Some("s1".into()), link: Some(message_link(b)) });
        assert_eq!(*from(&why, "body", "Thank you for the order."), FieldFrom::Inferred);
    }

    #[test]
    fn a_value_is_found_whole_whatever_its_case_and_an_amount_whatever_its_grouping() {
        let hay = fold_all("Please pay Invoice 42: €1,200.00 to Ada@Studio.example by 2026-12-25.");
        assert!(has_whole(&hay, &fold_all("ada@studio.example")));
        assert!(has_whole(&hay, &fold_all("invoice 42")));
        assert!(has_whole(&hay, &fold_all("2026-12-25")));
        // Part of a word, or of a number, isn't it.
        assert!(!has_whole(&hay, &fold_all("voice 42")));
        assert!(!has_whole(&hay, &fold_all("invoice 4")));
        assert!(!has_whole(&hay, ""));
        assert!(has_number(&hay, 1200.0));
        assert!(has_number(&hay, 42.0));
        assert!(!has_number(&hay, 120.0));
        let amount = Sought::of(&Leaf { field: "amount".into(), value: "1200".into(), number: true });
        assert!(amount.within(&hay));
        // The same digits as a text are looked for as written.
        let text = Sought::of(&Leaf { field: "amount".into(), value: "1200".into(), number: false });
        assert!(!text.within(&hay));
    }

    #[test]
    fn a_proposals_values_are_each_address_text_and_number_it_holds() {
        let input = json!({
            "to": "Ada Lovelace <ada@studio.example>, bo@studio.example",
            "subject": "Invoice 42",
            "amount": 1200,
            "urgent": true,
            "nothing": null,
            "files": ["f1", "f2"],
            "forward_files": [{"name": "quote.pdf"}],
        });
        let mut out = Vec::new();
        leaves("", &input, 0, &mut out);
        let said: Vec<(String, String)> = out.iter().map(|l| (l.field.clone(), l.value.clone())).collect();
        for want in [
            ("to", "ada@studio.example"),
            ("to", "bo@studio.example"),
            ("subject", "Invoice 42"),
            ("amount", "1200"),
            ("files", "f1"),
            ("files", "f2"),
            ("name", "quote.pdf"),
        ] {
            assert!(said.contains(&(want.0.to_string(), want.1.to_string())), "{want:?} in {said:?}");
        }
        assert_eq!(said.len(), 7, "{said:?}");
        assert!(out.iter().all(|l| l.number == (l.field == "amount")));
        assert_eq!(address_in(" Ada <ada@studio.example> "), "ada@studio.example");
        assert_eq!(address_in("bo@studio.example"), "bo@studio.example");
    }

    #[test]
    fn a_tools_own_words_are_not_the_chats_facts() {
        assert!(keyword("high"));
        assert!(keyword("drafts"));
        assert!(keyword("to_review"));
        assert!(!keyword("Archive"));
        assert!(!keyword("ada@studio.example"));
        assert!(!keyword("invoice 42"));
        assert!(!keyword("averyveryverylongword"));
    }
}
