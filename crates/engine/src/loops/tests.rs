//! Open loops as the session keeps them: in their sealed file, and through their commands; what
//! sets them moving, the agent woken for them, and the reports attached to them.

use mailcraft_model::{EmailAddress, Event, FolderRole, Job, MessageKey, Op, Summary};
use serde_json::json;

use super::*;
use crate::Session;

mod approving;
mod commands;
mod commitments;
mod held;
mod keeping;
mod reports;
mod revising;
mod sending;
mod standing;
mod together;
mod tools;
mod triggers;
mod unsettled;
mod viewing;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;
/// The engine tests' clock: a Wednesday, 12:00 UTC.
const TODAY: i64 = 1_791_979_200;
const HOUR: i64 = 3_600;

/// A loop the assistant made in chat `c1`, writing from the studio account.
fn agent_loop() -> LoopItem {
    LoopItem::new("l0123456789".into(), "Get the contract signed", "studio", "Sam@Studio.example", CreatedBy::Chat { id: "c1".into() }, NOW)
}

/// An IMAP account of Riley's with an Inbox, Sent and Archive, its Inbox's first look done.
fn studio(name: &str) -> (Session, String) {
    let (mut s, id) = crate::tests::server_account(
        name,
        json!({"email": "riley@studio.example", "password": "pw"}),
        &[("INBOX", FolderRole::Inbox), ("Sent", FolderRole::Sent), ("Archive", FolderRole::Archive)],
    );
    s.prefs.undo_send_secs = 0;
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.take_jobs();
    (s, id)
}

/// A model on this computer, which `account`'s mail may go to.
fn local_model(s: &mut Session, account: &str) {
    let v = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &v).unwrap();
    s.run("ai.allow", &json!({"account": account, "reach": "local"})).unwrap();
    s.take_jobs();
}

/// The agent's loop in `account` with Dana over the contract: its conversation began with
/// Dana's `<m1@client.example>`, it answered with `<m2@studio.example>` an hour ago (to Dana,
/// Lee in Cc, envelope id `mc.<id>.1`, from Outbox item 42), approved for three follow-ups; in
/// `state`. Its id.
fn contract_loop(s: &mut Session, account: &str, state: LoopState) -> String {
    let id = s.loop_id().unwrap();
    let new = LoopItem::new(id.clone(), "Get the contract signed", account, "riley@studio.example", CreatedBy::Chat { id: "c0".into() }, TODAY - DAY);
    let ids: Vec<String> = ["<m1@client.example>", "<m2@studio.example>"].map(String::from).into();
    let rcpt = |a: &str| RcptState { addr: a.into(), ..RcptState::default() };
    let send = LoopSend {
        compose_id: 42,
        outbox: Some(42),
        message_id: "<m2@studio.example>".into(),
        envid: format!("mc.{id}.1"),
        at: TODAY - HOUR,
        by: SentBy::Agent,
        recipients: vec![rcpt("dana@client.example"), rcpt("lee@client.example")],
        subject: "Contract".into(),
        counted: false,
    };
    let approval = ThreadApproval {
        account: account.into(),
        from: "riley@studio.example".into(),
        recipients: ["dana@client.example", "lee@client.example"].map(String::from).into(),
        thread_ids: ids.iter().cloned().collect(),
        subject_key: "contract".into(),
        sends_left: FOLLOW_UPS_DEFAULT,
        approved_at: TODAY - DAY,
        expires_at: TODAY + 30 * DAY,
        receipts: false,
    };
    let item = LoopItem {
        threads: vec![ThreadRef { root_id: "<m1@client.example>".into(), subject_key: "contract".into(), ids }],
        people: vec!["dana@client.example".into(), "lee@client.example".into()],
        sends: vec![send],
        approval: Some(approval),
        state,
        ..new
    };
    s.loop_add(item).unwrap();
    id
}

/// A message in `account`'s `folder` at `uid` from `from`, `id` its Message-ID, answering
/// `answers` (empty: none), come at `when`.
fn mail(account: &str, folder: &str, uid: u32, from: &str, id: &str, answers: &str, when: i64) -> Summary {
    Summary {
        key: MessageKey { account: account.into(), folder: folder.into(), validity: 7, uid },
        message_id: id.into(),
        from: EmailAddress::new("", from),
        to: vec![EmailAddress::new("", "riley@studio.example")],
        in_reply_to: answers.into(),
        references: if answers.is_empty() { Vec::new() } else { vec![answers.into()] },
        subject: "Re: Contract".into(),
        date: when,
        received: when,
        ..Default::default()
    }
}

/// Loop `id` as kept now.
fn kept(s: &mut Session, id: &str) -> LoopItem {
    s.loop_item(id).unwrap()
}

/// The changes queued for the server.
fn ops(s: &mut Session) -> Vec<Op> {
    s.take_jobs().into_iter().filter_map(|j| if let Job::Apply { op, .. } = j { Some(op) } else { None }).collect()
}

/// The chat `id`, as `assistant.chat` shows it.
fn chat(s: &mut Session, id: &str) -> serde_json::Value {
    s.run("assistant.chat", &json!({"chat": id})).unwrap()
}
