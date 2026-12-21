//! The scripts MailCraft starts with: copies the person can change, turn off or delete.

use super::*;

/// The scripts MailCraft starts with, copies the person can change, turn off or delete.
pub(crate) fn shipped() -> Vec<KeptScript> {
    let param = |name: &str, about: &str, kind: &str, required: bool| ScriptParam {
        name: name.into(),
        about: about.into(),
        kind: Some(kind.into()),
        required,
    };
    let days = |at_first: u32| param("days", &format!("How many days old at least ({at_first} when not said)"), "integer", false);
    let script = |name: &str, about: &str, params: Vec<ScriptParam>, code: &str| KeptScript {
        name: name.into(),
        about: about.into(),
        params,
        code: code.trim().into(),
        off: false,
        pinned: false,
        creator: ScriptCreator::MailCraft,
        agent_created: false,
        ..Default::default()
    };
    vec![
        script(
            "waiting_on_me",
            "Mail in the Inbox from people (not lists or mass senders) not answered yet, older than some days: each one's id, sender, subject and when it came.",
            vec![days(3)],
            WAITING_ON_ME,
        ),
        script(
            "waiting_on_them",
            "Mail the person sent that has no answer yet, older than some days: each one's id, who it went to, subject and when. Follow-ups can then be proposed with write_message.",
            vec![days(3)],
            WAITING_ON_THEM,
        ),
        script(
            "person_history",
            "A person's recent mail both ways, their contact card and the events they're in.",
            vec![
                param("who", "Their address, or a name", "string", true),
                param("days", "How far back, in days (90 when not said)", "integer", false),
            ],
            PERSON_HISTORY,
        ),
        script("today", "The day ahead: events in the next day, tasks late or due, flagged mail, and important mail unread.", Vec::new(), TODAY),
        script("tidy", "Proposes moving newsletters and other mail from lists in the Inbox, older than some days, to Archive.", vec![days(30)], TIDY),
    ]
}

const WAITING_ON_ME: &str = r#"
let days = if "days" in params { params.days } else { 3 };
let before = now() - days * 86400;
let found = find_messages(#{folder: "inbox", limit: 50});
let waiting = found.messages.filter(|m| !m.answered && !m.bulk && m.date < before);
waiting.map(|m| #{id: m.id, from: m.from, subject: m.subject, when: m.when})
"#;

const WAITING_ON_THEM: &str = r#"
let days = if "days" in params { params.days } else { 3 };
let before = now() - days * 86400;
let found = find_messages(#{query: "is:awaiting", limit: 50});
let waiting = found.messages.filter(|m| m.date < before);
waiting.map(|m| #{id: m.id, to: m.to, subject: m.subject, when: m.when})
"#;

const PERSON_HISTORY: &str = r#"
let who = params.who;
let days = if "days" in params { params.days } else { 90 };
let since = now() - days * 86400;
let row = |m| #{id: m.id, subject: m.subject, when: m.when, files: m.files};
let from_them = find_messages(#{query: `from:${who}`, limit: 20}).messages.filter(|m| m.date >= since);
let to_them = find_messages(#{query: `to:${who}`, limit: 20}).messages.filter(|m| m.date >= since);
#{
    people: find_people(#{query: who, limit: 5}).people,
    from_them: from_them.map(row),
    to_them: to_them.map(row),
    events: find_events(#{query: `attendee:${who}`, when: "all", limit: 10}).events
}
"#;

const TODAY: &str = r#"
let soon = now() + 86400;
let events = find_events(#{when: "upcoming", limit: 20}).events.filter(|e| e.start < soon);
let tasks = find_tasks(#{limit: 50}).tasks.filter(|t| !t.done && (t.late || type_of(t.due) == "string"));
let row = |m| #{id: m.id, from: m.from, subject: m.subject, when: m.when};
#{
    events: events.map(|e| #{id: e.id, when: e.when, summary: e.summary, location: e.location}),
    tasks: tasks.map(|t| #{id: t.id, title: t.title, due: t.due, late: t.late}),
    flagged: find_messages(#{query: "is:flagged", limit: 20}).messages.map(row),
    important_unread: find_messages(#{query: "is:unread is:important", limit: 20}).messages.map(row)
}
"#;

const TIDY: &str = r#"
let days = if "days" in params { params.days } else { 30 };
let before = now() - days * 86400;
let old = find_messages(#{folder: "inbox", limit: 50}).messages.filter(|m| m.bulk && m.date < before);
if old.len() == 0 {
    return "Nothing to tidy.";
}
let ids = old.map(|m| m.id);
move_messages(#{ids: ids, folder: "archive"});
`Proposed for Archive, from lists: ${ids.len()}`
"#;
