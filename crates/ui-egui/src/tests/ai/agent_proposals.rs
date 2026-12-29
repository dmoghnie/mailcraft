//! UI tests: an outside agent's proposals (design G, section 4), and Always allow for outside
//! agents in the window (section 5). A proposal answers at once and is read later, whatever
//! became of the connection that made it; it waits in the asking window, or, put off with Later,
//! in Waiting for you and File › Options › AI agents.

use super::*;
use crate::AgentAnswer;
use crate::app::proposals::{KEPT_SECONDS, PROPOSALS_MOST};
use mailcraft_engine::allowing::AllowSource;
use serde_json::Value;

/// The sample let agents ask, its Inbox shown.
fn let_in(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    frame(&ctx, &mut a, vec![]);
    (a, ctx)
}

/// What `method` with `params` answered at once (a proposal never waits).
fn now(a: &mut MailApp, method: &str, params: Value) -> Result<Value, String> {
    match a.agent_request(method, &params) {
        AgentAnswer::Now(r) => r,
        AgentAnswer::Asking(t) => panic!("{method} waited, under {t}"),
    }
}

fn propose(a: &mut MailApp, command: &str, params: Value) -> String {
    let made = now(a, "engine.propose", json!({"command": command, "params": params, "agent": "Claude Code"})).unwrap();
    made["proposal"].as_str().unwrap().to_string()
}

fn state(a: &mut MailApp, id: &str) -> Value {
    now(a, "engine.proposal", json!({"proposal": id})).unwrap()
}

/// A message of the Inbox shown that isn't flagged.
fn first_key(a: &MailApp) -> String {
    a.session.list.iter().find(|m| !m.flags.flagged).map(|m| m.key.to_id()).unwrap()
}

fn flagged(a: &MailApp, key: &str) -> bool {
    let key = mailcraft_engine::model::MessageKey::from_id(key).unwrap();
    a.session.summary(&key).is_some_and(|m| m.flags.flagged)
}

#[test]
fn a_proposal_answers_at_once_and_is_read_when_decided() {
    let (mut a, ctx) = let_in("proposal-allowed");
    let key = first_key(&a);
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    assert!(id.starts_with('p'), "{id}");
    assert_eq!(state(&mut a, &id)["state"], "waiting");
    assert!(!flagged(&a, &key), "nothing runs before the person allows it");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    for want in ["An AI agent asks", "Allow", "Always allow", "Later", "Deny"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    // Who asks, in the question's first line.
    assert!(texts.iter().any(|t| t.starts_with("“Claude Code”, an AI agent, wants to: ")), "{texts:?}");
    // Allow waits a moment as a question comes to the front (a frame is a 60th of a second).
    for _ in 0..70 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Allow");
    frame(&ctx, &mut a, vec![]);
    // The window's control channel has no request waiting on it: its answer is the proposal's.
    assert!(a.agent_decisions().is_empty());
    let read = state(&mut a, &id);
    assert_eq!(read["state"], "ran", "{read}");
    assert!(flagged(&a, &key));
    let listed = now(&mut a, "engine.proposals", json!({})).unwrap();
    assert_eq!(listed["proposals"][0]["proposal"], json!(id), "{listed}");
    // One MailCraft doesn't know (an earlier window's, or made up): gone.
    assert_eq!(state(&mut a, "p1-1")["state"], "gone");
    assert!(now(&mut a, "engine.proposal", json!({"proposal": 7})).is_err());
}

#[test]
fn a_denied_proposal_reads_denied_and_a_withdrawn_one_withdrawn() {
    let (mut a, ctx) = let_in("proposal-denied");
    let key = first_key(&a);
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Deny");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(state(&mut a, &id)["state"], "denied");
    assert!(!flagged(&a, &key));
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    let back = now(&mut a, "engine.withdraw", json!({"proposal": id})).unwrap();
    assert_eq!(back["state"], "withdrawn", "{back}");
    assert!(!a.agents_waiting() && !flagged(&a, &key));
}

#[test]
fn an_account_kept_meanwhile_fails_the_proposal_and_nothing_runs() {
    let (mut a, ctx) = let_in("proposal-kept");
    let key = first_key(&a);
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    frame(&ctx, &mut a, vec![]);
    let read = state(&mut a, &id);
    assert_eq!(read["state"], "failed", "{read}");
    assert!(!flagged(&a, &key));
}

#[test]
fn proposals_are_capped() {
    let (mut a, _ctx) = let_in("proposal-cap");
    for _ in 0..PROPOSALS_MOST {
        propose(&mut a, "view.calendar", json!({}));
    }
    let refused = now(&mut a, "engine.propose", json!({"command": "view.calendar"})).unwrap_err();
    assert!(refused.contains("already wait"), "{refused}");
    // The blocking asks have their own room still.
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.mail"})), AgentAnswer::Asking(_)));
    // The agents' store's own changes aren't proposals.
    assert!(now(&mut a, "engine.propose", json!({"command": "agents.messageSend"})).is_err());
}

#[test]
fn later_puts_a_proposal_off_to_file_options() {
    let (mut a, ctx) = let_in("proposal-later");
    let _id = propose(&mut a, "view.calendar", json!({}));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Later");
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(!texts.iter().any(|t| t == "An AI agent asks"), "out of the asking window: {texts:?}");
    let _tall = super::windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::Agents);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    for want in ["Proposals waiting", "An AI agent proposes: Calendar", "Show"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    click_named(&ctx, &mut a, "An AI agent proposes: Calendar: Show");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.agents.asks.iter().all(|x| !x.later), "back in the asking window");
}

/// A proposal put off with Later is found again with no model set up and File › Options never
/// opened (fork issue 185): Activity counts it, its Show brings Waiting for you, where its row
/// says it's put off and offers Show alone, never Allow, and Show brings it back to the asking
/// window. One that ended unanswered meanwhile (taken back by its agent, or expired) is said
/// so, counted no more, until it's put away.
#[test]
fn a_proposal_put_off_is_found_again_in_waiting_for_you_without_a_model() {
    let (mut a, ctx) = let_in("proposal-later-found");
    let clock = std::sync::Arc::new(std::sync::Mutex::new(NOW));
    a.services = Box::new(Ticking(clock.clone(), std::sync::Arc::default()));
    assert!(a.session.prefs.ai.profiles.is_empty(), "no model set up");
    let size = super::windows::layout::SIZE.with(std::cell::Cell::get);
    let frames = |a: &mut MailApp| (0..3).for_each(|_| frame(&ctx, a, vec![]));
    let waits = |a: &MailApp| a.ui.activity.current.needs.iter().find(|p| p.key == "review").cloned();
    let put_off = |a: &mut MailApp| {
        let id = propose(a, "view.calendar", json!({}));
        frames(a);
        click_named(&ctx, a, "Later");
        frames(a);
        id
    };
    let first = put_off(&mut a);
    let review = waits(&a).expect("counted in Activity");
    assert_eq!((review.title.as_str(), review.detail.as_str()), ("Waiting for you: 1", "An AI agent proposes: Calendar"));
    a.act(review.action.as_ref().map(|(_, d)| d.action()).expect("its Show"));
    frames(&mut a);
    assert!(a.ui.backstage.is_none(), "not in File › Options");
    let t = drawn_strings(&ctx, &mut a, size);
    for want in ["Waiting for you: 1", "An AI agent proposes: Calendar", "Put off", "Set up AI"] {
        assert!(has(&t, want), "{want}: {t:?}");
    }
    let shown = named(&ctx, &mut a, size);
    let row = shown.iter().find(|n| n.label.as_deref() == Some("An AI agent proposes: Calendar")).expect("its row");
    assert_eq!(row.description.as_deref(), Some("Put off · Show it to answer it"));
    assert!(!shown.iter().any(|n| matches!(n.name(), Some("Allow" | "Always allow" | "Deny"))), "its row gives no way to answer it unread");
    click_named(&ctx, &mut a, "Show");
    frames(&mut a);
    assert!(a.ui.agents.asks.iter().all(|x| !x.later), "back in the asking window");
    assert!(has(&drawn_strings(&ctx, &mut a, size), "Later"), "to be answered there");
    // Put off again, and taken back by its agent: said so, and counted no more.
    click_named(&ctx, &mut a, "Later");
    frames(&mut a);
    now(&mut a, "engine.withdraw", json!({"proposal": first})).unwrap();
    frames(&mut a);
    assert!(has(&drawn_strings(&ctx, &mut a, size), "Withdrawn: nothing ran"));
    assert!(waits(&a).is_none(), "nothing waits");
    click_named(&ctx, &mut a, "Dismiss");
    frames(&mut a);
    assert!(!has(&drawn_strings(&ctx, &mut a, size), "Withdrawn: nothing ran"), "put away");
    // Another, put off and unanswered for a day: expired, said so.
    let second = put_off(&mut a);
    *clock.lock().unwrap() += KEPT_SECONDS;
    frames(&mut a);
    assert_eq!(state(&mut a, &second)["state"], "expired");
    assert!(has(&drawn_strings(&ctx, &mut a, size), "Expired: nothing ran"));
    assert!(waits(&a).is_none(), "nothing waits");
}

#[test]
fn a_rule_for_outside_agents_runs_a_proposal_at_once_but_never_after_new_mail() {
    let (mut a, _ctx) = let_in("proposal-ruled");
    let key = first_key(&a);
    a.run("assistant.allow", json!({"action": "flag", "accounts": ["sample"], "source": {"kind": "outsideAgents"}}));
    let made = now(&mut a, "engine.propose", json!({"command": "mail.flag", "params": {"keys": [key]}, "fromMail": true})).unwrap();
    assert_eq!(made["state"], "waiting", "woken by arriving mail: asked");
    let made = now(&mut a, "engine.propose", json!({"command": "mail.flag", "params": {"keys": [key]}})).unwrap();
    assert_eq!(made["state"], "ran", "{made}");
    assert!(flagged(&a, &key));
    // The log says what let it run unasked.
    let unasked = a.agents_log().last().and_then(|l| l.unasked).map(crate::app::agents::noted::unasked_text);
    assert_eq!(unasked, Some("Without asking: your rule covers it"));
    // Nor for a delete, whatever the rules.
    a.run("assistant.allow", json!({"action": "moveMessages", "accounts": ["sample"], "source": {"kind": "outsideAgents"}}));
    for (command, params) in [("mail.move", json!({"keys": [key], "folder": "Trash"})), ("mail.delete", json!({"keys": [key]}))] {
        let answer = a.agent_request("engine.execute", &json!({"command": command, "params": params}));
        assert!(matches!(answer, AgentAnswer::Asking(_)), "{command}: {answer:?}");
    }
}

#[test]
fn the_hours_cap_asks_again() {
    let (mut a, _ctx) = let_in("proposal-cap-hour");
    let key = first_key(&a);
    a.run("assistant.allow", json!({"action": "markRead", "accounts": ["sample"], "source": {"kind": "outsideAgents"}}));
    let mark = json!({"command": "mail.toggleRead", "params": {"keys": [key]}});
    for _ in 0..mailcraft_engine::allowing::AUTO_CHANGES_MOST {
        assert!(matches!(a.agent_request("engine.execute", &mark), AgentAnswer::Now(Ok(_))));
    }
    assert!(matches!(a.agent_request("engine.execute", &mark), AgentAnswer::Asking(_)), "past the hour's 30");
    a.agents_refuse_all(crate::AGENTS_OFF);
    a.session.clock.now += 3600;
    assert!(matches!(a.agent_request("engine.execute", &mark), AgentAnswer::Now(Ok(_))), "an hour on");
}

#[test]
fn a_proposal_unanswered_for_a_day_expires() {
    let (mut a, ctx) = let_in("proposal-expired");
    let clock = std::sync::Arc::new(std::sync::Mutex::new(NOW));
    a.services = Box::new(Ticking(clock.clone(), std::sync::Arc::default()));
    frame(&ctx, &mut a, vec![]);
    let id = propose(&mut a, "view.calendar", json!({}));
    *clock.lock().unwrap() += KEPT_SECONDS;
    frame(&ctx, &mut a, vec![]);
    assert_eq!(state(&mut a, &id)["state"], "expired");
    assert!(!a.agents_waiting());
    *clock.lock().unwrap() += KEPT_SECONDS;
    frame(&ctx, &mut a, vec![]);
    assert_eq!(state(&mut a, &id)["state"], "gone", "let go a day on");
}

/// The asking window with a proposal: in light, dark and German, every line in it.
#[test]
fn the_asking_window_with_later_reads_in_each_look() {
    let (mut a, ctx) = let_in("proposal-looks");
    let key = first_key(&a);
    let _id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    for (dark, lang, later) in [(false, "", "Later"), (true, "", "Later"), (false, "de", "Später")] {
        let _dressed = super::windows::layout::Dressed::new(egui::vec2(1280.0, 800.0), lang);
        a.ui.dark = Some(dark);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 800.0));
        assert!(texts.iter().any(|t| t == later), "{lang} dark {dark}: {texts:?}");
    }
    assert_eq!(a.session.prefs.ai.always.iter().filter(|r| r.source == AllowSource::OutsideAgents).count(), 0, "nothing allowed by looking");
}

/// The notifications shown (each id and its buttons' ids), and the buttons the test presses.
#[derive(Default)]
struct Noticed {
    shown: Vec<(u64, Vec<String>)>,
    bodies: Vec<String>,
    pressed: Vec<(u64, String)>,
}

struct Notifying(std::sync::Arc<std::sync::Mutex<Noticed>>);

impl crate::Services for Notifying {
    stub_services!();
    fn notify_mail(&mut self, _wake: &egui::Context, n: &crate::MailNotice<'_>) {
        let buttons = n.buttons.iter().map(|(id, _)| (*id).to_string()).collect();
        let mut noticed = self.0.lock().unwrap();
        noticed.shown.push((n.id, buttons));
        noticed.bodies.push(n.body.to_string());
    }
    fn notices_pressed(&mut self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.0.lock().unwrap().pressed)
    }
}

/// Owner decision 7: a proposal is said in a notification as it comes, with Approve only where
/// Undo puts its change back; Approve runs it, as Allow would.
#[test]
fn a_proposal_is_notified_with_approve_only_where_undo_puts_it_back() {
    let (mut a, ctx) = let_in("proposal-noticed");
    let noticed = std::sync::Arc::new(std::sync::Mutex::new(Noticed::default()));
    a.services = Box::new(Notifying(noticed.clone()));
    let key = first_key(&a);
    let flag = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    let view = propose(&mut a, "view.calendar", json!({}));
    frame(&ctx, &mut a, vec![]);
    let shown = noticed.lock().unwrap().shown.clone();
    assert_eq!(shown.iter().map(|(_, b)| b.clone()).collect::<Vec<_>>(), [vec!["approve", "open"], vec!["open"]], "{shown:?}");
    noticed.lock().unwrap().pressed.push((shown[0].0, "approve".into()));
    noticed.lock().unwrap().pressed.push((shown[1].0, "approve".into()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(state(&mut a, &flag)["state"], "ran");
    assert!(flagged(&a, &key));
    assert_eq!(state(&mut a, &view)["state"], "waiting", "no Approve for it: shown instead");
    assert_eq!(a.session.module, mailcraft_engine::Module::Mail);
}

/// A proposal whose notification can't say all of what it's about has Open alone, though Undo
/// would put its change back: a button there decides only what the notification says in full
/// (fork issue 187).
#[test]
fn a_proposal_not_said_in_full_is_opened_not_approved() {
    let (mut a, ctx) = let_in("proposal-not-whole");
    let noticed = std::sync::Arc::new(std::sync::Mutex::new(Noticed::default()));
    a.services = Box::new(Notifying(noticed.clone()));
    let key = first_key(&a);
    propose(&mut a, "mail.flag", json!({"keys": [key]}));
    // More to say of it than a notification shows.
    let ask = a.ui.agents.asks.last_mut().expect("it waits");
    ask.about = vec!["Message: ".to_string() + &"long ".repeat(200)];
    frame(&ctx, &mut a, vec![]);
    let noticed = noticed.lock().unwrap();
    assert_eq!(noticed.shown[0].1, ["open"], "Open alone");
    assert!(!noticed.bodies[0].contains("long long"), "what doesn't fit isn't cut mid-way: {:?}", noticed.bodies[0]);
}

/// What an agent asks for now is said in its notification under the same policy as what it
/// proposes: nothing of what it names where an account kept online only is in it. It named the
/// message, its sender and whom it's for.
#[test]
fn a_live_request_of_mail_kept_online_only_names_no_message_in_its_notification() {
    let (mut a, ctx) = let_in("ask-online-only");
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Recorder(said.clone()));
    let key = first_key(&a);
    let message = a.session.summary(&mailcraft_engine::model::MessageKey::from_id(&key).unwrap()).unwrap();
    let (subject, from, name) = (message.subject.clone(), message.from.email.clone(), message.from.name.clone());
    // Named in full while its account's mail is kept here.
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "mail.delete", "params": {"keys": [key]}})), AgentAnswer::Asking(_)));
    frame(&ctx, &mut a, vec![]);
    let body = said.lock().unwrap().last().map(|(_, body): &(String, String)| body.clone()).expect("told of");
    assert!(body.contains(subject.as_str()), "what it's about: {body}");
    a.agents_refuse_all(crate::AGENTS_OFF);
    // Kept online only: the notification says what the agent wants, and nothing of the message.
    a.session.accounts[0].config.imap.host = "imap.studio.example".into();
    a.session.accounts[0].config.online_only = true;
    assert!(a.session.accounts[0].config.keeps_online());
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "mail.delete", "params": {"keys": [key]}})), AgentAnswer::Asking(_)));
    frame(&ctx, &mut a, vec![]);
    let body = said.lock().unwrap().last().map(|(_, body)| body.clone()).expect("told of");
    assert!([subject, from, name].iter().all(|said| !body.contains(said.as_str())), "{body}");
    assert!(body.starts_with("An AI agent wants to: "), "{body}");
}

/// The asking window's Details say who is behind a request, as a change's card does (fork issue
/// 193): the request by its own number, MailCraft's, apart from the name its app gives itself;
/// that MailCraft can't check whom it works for; and that the person decides. Beside the request
/// the agent is named once, in the question's first line: no line of its own says it again.
#[test]
fn the_asking_window_says_who_is_behind_a_request() {
    let (mut a, ctx) = let_in("proposal-who");
    let key = first_key(&a);
    propose(&mut a, "mail.flag", json!({"keys": [key]}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let ticket = a.ui.agents.asks.first().map(|ask| ask.ticket).expect("it waits");
    let size = super::windows::layout::SIZE.with(std::cell::Cell::get);
    let claims = |texts: &[String]| texts.iter().filter(|t| t.as_str() == "Its app says it is Claude Code").count();
    // Details folded: the first line alone names it.
    let texts = drawn_strings(&ctx, &mut a, size);
    let named = texts.iter().filter(|t| t.contains("Claude Code")).collect::<Vec<_>>();
    assert!(matches!(named.as_slice(), [first] if first.starts_with("“Claude Code”, an AI agent, wants to: ")), "once, in the first line: {texts:?}");
    assert_eq!(claims(&texts), 0, "no line of its own beside the request: {texts:?}");
    click_named(&ctx, &mut a, "Details");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, size);
    let requested = format!("Requested by: An outside AI agent (request {ticket})");
    let unknown = "Working for: Not known: MailCraft can't check whom an outside agent works for";
    for want in [requested.as_str(), unknown, "Decision owner: You"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.starts_with("“Claude Code”, an AI agent, wants to: ")), "the first line stays: {texts:?}");
    assert_eq!(claims(&texts), 1, "its own say, in its details alone, never in MailCraft's name for it: {texts:?}");
}

/// File › Options › AI agents lists the rules for outside agents, each forgotten there.
#[test]
fn the_rules_for_outside_agents_are_listed_and_forgotten_in_options() {
    let (mut a, ctx) = let_in("proposal-rules-listed");
    a.run("assistant.allow", json!({"action": "flag", "accounts": ["sample"], "source": {"kind": "outsideAgents"}}));
    a.run("assistant.allow", json!({"action": "flag", "accounts": ["sample"]}));
    let _tall = super::windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::Agents);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    for want in ["Always allowed for AI agents", "Flagging"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    click_named(&ctx, &mut a, "Flagging: Forget");
    frame(&ctx, &mut a, vec![]);
    let sources: Vec<AllowSource> = a.session.prefs.ai.always.iter().map(|r| r.source.clone()).collect();
    assert_eq!(sources, [AllowSource::Chats], "the chats' rule stays");
}

/// Issue #4: a proposal naming mail of an account kept online only says neither its subject nor
/// its sender in the notification (the system keeps its notifications), whatever the command.
#[test]
fn a_proposal_of_mail_kept_online_only_names_no_message_in_its_notification() {
    let (mut a, ctx) = let_in("proposal-online-only");
    let noticed = std::sync::Arc::new(std::sync::Mutex::new(Noticed::default()));
    a.services = Box::new(Notifying(noticed.clone()));
    let key = first_key(&a);
    let message = a.session.summary(&mailcraft_engine::model::MessageKey::from_id(&key).unwrap()).unwrap();
    let (subject, from, name) = (message.subject.clone(), message.from.email.clone(), message.from.name.clone());
    a.session.accounts[0].config.imap.host = "imap.studio.example".into();
    a.session.accounts[0].config.online_only = true;
    assert!(a.session.accounts[0].config.keeps_online());
    propose(&mut a, "mail.delete", json!({"keys": [key]}));
    frame(&ctx, &mut a, vec![]);
    let bodies = noticed.lock().unwrap().bodies.clone();
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert!([subject, from, name].iter().all(|said| !bodies[0].contains(said.as_str())), "{bodies:?}");
    assert_eq!(noticed.lock().unwrap().shown[0].1, ["open"], "Open alone");
}

/// A command an agent waits on is asked before the proposals waiting: nobody waits on a
/// proposal, while the command's ten minutes run.
#[test]
fn a_command_waited_on_is_asked_before_a_proposal() {
    let (mut a, ctx) = let_in("proposal-behind");
    propose(&mut a, "view.calendar", json!({}));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.mail"})), AgentAnswer::Asking(_)));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|t| t == "An AI agent wants to: Mail"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Later"), "the command waited on has no Later: {texts:?}");
}

/// A script proposed is read in full in the asking window before it's allowed: File › Options ›
/// AI agents brings it there (Show), with no Allow of its own for it.
#[test]
fn a_script_proposed_is_never_allowed_from_options_unread() {
    let (mut a, ctx) = let_in("proposal-script-options");
    propose(&mut a, "script.run", json!({"code": "40 + 2"}));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Later");
    frame(&ctx, &mut a, vec![]);
    let _tall = super::windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::Agents);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let what = "An AI agent proposes: Run a script MailCraft's AI keeps, or one of your own, to read";
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    assert!(texts.iter().any(|t| t == what), "{texts:?}");
    let named: Vec<String> = super::named(&ctx, &mut a, egui::vec2(1280.0, 8000.0)).iter().filter_map(|n| n.label.clone()).collect();
    assert!(named.iter().any(|n| *n == format!("{what}: Show")), "{named:?}");
    assert!(!named.iter().any(|n| *n == format!("{what}: Allow")), "{named:?}");
}
