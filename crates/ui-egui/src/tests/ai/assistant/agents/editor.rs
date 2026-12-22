//! Making and changing an agent (issue #236, design 6.4, 5): **New agent** on the Agents view
//! opens the editor, which says what's missing under its field and saves an agent with nothing
//! granted; **Edit agent** in an agent's head changes it, and **Delete agent…** asks first. An
//! agent's head runs one of its triggers from the **Run now** menu. A chat begun in an agent's
//! box is one of its conversations, names its agent, and says where its agent's instructions
//! changed. What an agent is granted is listed with **Revoke**, undone from the notice. Cost is
//! written as money.

use super::*;
use crate::Dialog;
use mailcraft_engine::blueprints::{Agent, Only};

/// The agent called `name`, as kept.
fn agent(a: &mut MailApp, name: &str) -> Agent {
    a.session.agents().into_iter().find(|x| x.name == name).unwrap_or_else(|| panic!("no agent {name}"))
}

/// An agent the person made, reading the sample account, with `more` of `agent.save`'s params.
fn made(a: &mut MailApp, name: &str, more: serde_json::Value) -> String {
    let mut v = json!({"name": name, "accounts": ["sample"]});
    for (k, x) in more.as_object().cloned().unwrap_or_default() {
        v[k] = x;
    }
    a.session.run("agent.save", &v).unwrap()["id"].as_str().unwrap().to_string()
}

/// The editor's form, while it's open.
fn form(a: &mut MailApp) -> &mut crate::dialogs::AgentForm {
    match a.ui.dialog.as_mut() {
        Some(Dialog::Agent(f)) => f,
        other => panic!("the agent editor isn't open: {other:?}"),
    }
}

/// A window tall enough for the whole editor: what's under its fold is drawn too.
fn tall() {
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 1400.0)));
}

/// The box of agent `name` expanded on the board.
fn expanded(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    open_view(ctx, a);
    pick(ctx, a, &format!("{name}, "));
    settle(ctx, a);
}

/// New agent is the view's one accent button. The editor it opens has every field under its
/// label, says what's missing under its field once Save is tried, and saves an agent that
/// reads the account ticked and is granted nothing; a name taken is said under the name.
#[test]
fn new_agent_opens_the_editor_which_says_what_is_missing_and_saves() {
    let (mut a, ctx) = ready_agents("agents-editor-new");
    // In the window as it usually is, the form scrolls and its buttons stay in sight.
    open_view(&ctx, &mut a);
    press(&ctx, &mut a, Role::Button, "New agent");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Name") && has(&t, "Save") && has(&t, "Cancel"), "its buttons under what scrolls: {t:?}");
    a.ui.dialog = None;
    tall();
    settle(&ctx, &mut a);
    press(&ctx, &mut a, Role::Button, "New agent");
    assert!(matches!(a.ui.dialog, Some(Dialog::Agent(_))), "the editor");
    let t = drawn_strings(&ctx, &mut a, size());
    for label in ["New agent", "Name", "What it's for", "Instructions", "Model", "Tools", "Mail it may read", "Triggers", "Grants", "Save", "Cancel"]
    {
        assert!(has(&t, label), "{label}: {t:?}");
    }
    assert!(has(&t, "The chat model") && has(&t, "All tools") && has(&t, "Read only"), "{t:?}");
    assert!(!has(&t, "Delete agent…"), "nothing to delete yet: {t:?}");
    assert!(form(&mut a).accounts.these.is_empty() && !form(&mut a).accounts.all, "no account ticked");
    // Saved with nothing in it: what's missing is said under its field, and nothing is made.
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Give the agent a name") && has(&t, "Choose at least one account"), "{t:?}");
    assert_eq!(a.session.agents().len(), 2, "the Assistant and the automation's");
    // Named, its account ticked from the form: saved, with nothing granted.
    form(&mut a).name = "PostScan filer".into();
    form(&mut a).instructions = "File each scan by its sender.".into();
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Riley Moreno");
    settle(&ctx, &mut a);
    assert!(form(&mut a).accounts.these.contains("sample"), "ticked by its name");
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "saved, and put away");
    let kept = agent(&mut a, "PostScan filer");
    assert_eq!(kept.accounts, Only::These(["sample".to_string()].into()));
    assert_eq!((kept.grants, kept.instructions.as_str()), (Default::default(), "File each scan by its sender."));
    assert!(first_named(&ctx, &mut a, "PostScan filer, Idle").is_some(), "its box on the board");
    // A name another agent has: said under the name, the form kept.
    press(&ctx, &mut a, Role::Button, "New agent");
    form(&mut a).name = "postscan filer".into();
    form(&mut a).accounts.these.insert("sample".into());
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(matches!(a.ui.dialog, Some(Dialog::Agent(_))) && has(&t, "An agent named postscan filer is kept already"), "{t:?}");
}

/// Edit agent opens the editor on the agent, with what AI settings hold to grant; saved, the
/// agent is changed. Delete agent… asks first, in an alert: Cancel leaves it, the red button
/// deletes it and puts the board back.
#[test]
fn an_agent_is_edited_and_deleted_once_confirmed() {
    let (mut a, ctx) = ready_agents("agents-editor-edit");
    tall();
    a.run("ai.webFetch", json!({"on": true}));
    let id = made(&mut a, "PostScan filer", json!({"instructions": "File each scan by its sender."}));
    a.run("automation.save", json!({"name": "Scans in", "job": "File it", "when": {"kind": "arrives", "query": "subject:scan"}, "agent": id}));
    expanded(&ctx, &mut a, "PostScan filer");
    click_named(&ctx, &mut a, "Edit agent");
    settle(&ctx, &mut a);
    assert_eq!(form(&mut a).instructions, "File each scan by its sender.");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Edit agent") && has(&t, "Delete agent…") && has(&t, "Add trigger"), "{t:?}");
    assert!(t.iter().any(|x| x.starts_with("Scans in · ")), "its trigger, and when it runs: {t:?}");
    assert!(has(&t, "The web"), "what AI settings hold to grant: {t:?}");
    // Its trigger opens the automation's dialog over the form, which comes back as it closes.
    click_named(&ctx, &mut a, "Edit: Scans in");
    settle(&ctx, &mut a);
    assert!(matches!(&a.ui.dialog, Some(Dialog::Automation(f)) if f.agent.as_deref() == Some(id.as_str())), "its trigger's dialog");
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Change a trigger"));
    click_named(&ctx, &mut a, "Cancel");
    settle(&ctx, &mut a);
    form(&mut a).instructions = "File each scan by its date.".into();
    form(&mut a).web = true;
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    let kept = agent(&mut a, "PostScan filer");
    assert_eq!((kept.rev, kept.instructions.as_str(), kept.grants.web), (2, "File each scan by its date.", true));
    // Delete agent… asks first.
    click_named(&ctx, &mut a, "Edit agent");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Delete agent…");
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.as_ref().is_some_and(|d| matches!(d, Dialog::DeleteAgent { .. }) && d.is_alert()), "asked first");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Delete the agent PostScan filer?") && t.iter().any(|x| x.contains("can't be undone")), "{t:?}");
    click_named(&ctx, &mut a, "Cancel");
    settle(&ctx, &mut a);
    assert_eq!(a.session.agents().len(), 3, "left as it was");
    click_named(&ctx, &mut a, "Edit agent");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Delete agent…");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Delete agent");
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && !a.session.agents().iter().any(|x| x.name == "PostScan filer"), "deleted");
    assert!(a.session.ai.assistant.automations().iter().all(|x| x.name != "Scans in"), "its trigger with it");
    assert!(a.ui.assistant.agents.board.open.is_none(), "the board again");
}

/// Run now in an agent's head is a menu of its triggers: the one chosen runs, and its run is
/// the conversation shown.
#[test]
fn run_now_is_a_menu_of_the_agents_triggers() {
    let (mut a, ctx) = ready_agents("agents-editor-run");
    let id = made(&mut a, "PostScan filer", json!({}));
    for name in ["Scans in", "Weekly check"] {
        a.run("automation.save", json!({"name": name, "job": "File it", "when": {"kind": "daily", "at": "09:00"}, "agent": id}));
    }
    expanded(&ctx, &mut a, "PostScan filer");
    let names = |ctx: &egui::Context, a: &mut MailApp| -> Vec<String> {
        named(ctx, a, size()).iter().filter(|n| n.role == Role::Button).filter_map(|n| n.name().map(str::to_string)).collect()
    };
    assert!(!names(&ctx, &mut a).iter().any(|n| n == "Weekly check"), "the menu is shut");
    click_named(&ctx, &mut a, "Run now");
    settle(&ctx, &mut a);
    let shown = names(&ctx, &mut a);
    assert!(shown.iter().any(|n| n == "Scans in") && shown.iter().any(|n| n == "Weekly check"), "each of its triggers: {shown:?}");
    click_named(&ctx, &mut a, "Weekly check");
    settle(&ctx, &mut a);
    let ran =
        |a: &MailApp, name: &str| a.session.ai.assistant.automations().iter().find(|x| x.name == name).and_then(|x| x.last.as_ref()?.chat.clone());
    let run = ran(&a, "Weekly check").expect("it ran");
    assert!(ran(&a, "Scans in").is_none(), "the other didn't");
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(run.as_str()), "its run shown beside the agent's summary");
}

/// What's said in an agent's box with no conversation picked begins one of that agent's; the
/// chat names its agent, and says where its agent's instructions changed.
#[test]
fn a_chat_begun_in_an_agents_box_is_its_conversation_and_says_so() {
    let (mut a, ctx) = ready_agents("agents-editor-chat");
    let id = made(&mut a, "PostScan filer", json!({"instructions": "File each scan by its sender."}));
    expanded(&ctx, &mut a, "PostScan filer");
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "A new conversation of PostScan filer"));
    a.ui.assistant.draft = "File what came in".into();
    a.ui.assistant.focus = true;
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(egui::Key::Enter, Modifiers::NONE)]);
    settle(&ctx, &mut a);
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    assert_eq!(a.session.agent_of_chat(&chat), id, "one of its conversations");
    model_says(&mut a, &chat, "Nothing to file.", None, &[]);
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Agent:") && has(&t, "Running (0)") && has(&t, "Earlier (1)"), "{t:?}");
    assert!(named(&ctx, &mut a, size()).iter().any(|n| n.name() == Some("Agent: PostScan filer")), "named whole to a screen reader");
    // The Assistant's own chat names no agent.
    a.ui.assistant.agents_open = false;
    a.ui.assistant.select_chat(None);
    a.run("assistant.send", json!({"text": "What needs me?"}));
    settle(&ctx, &mut a);
    assert!(!has(&drawn_strings(&ctx, &mut a, size()), "Agent:"));
    // Its instructions changed: said once, where the next reply begins.
    a.session.run("agent.save", &json!({"id": id, "instructions": "File each scan by its date."})).unwrap();
    a.run("assistant.send", json!({"chat": chat, "text": "And now?"}));
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert_eq!(t.iter().filter(|x| x.starts_with("This agent's instructions changed ")).count(), 1, "{t:?}");
}

/// An agent's grants are listed in its box, each with Revoke; what it's always allowed, with
/// Forget. Each is taken at once, said in a notice with Undo, which puts it back.
#[test]
fn a_grant_is_revoked_from_the_box_and_put_back_by_undo() {
    let (mut a, ctx) = ready_agents("agents-editor-grants");
    a.run("ai.webFetch", json!({"on": true}));
    let id = made(&mut a, "PostScan filer", json!({"grants": {"web": true}}));
    a.run("assistant.allow", json!({"action": "moveMessages", "accounts": ["sample"], "source": {"kind": "agent", "id": id}}));
    expanded(&ctx, &mut a, "PostScan filer");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Grants") && has(&t, "The web") && has(&t, "Always allowed: Moving messages"), "{t:?}");
    let web = |a: &mut MailApp| agent(a, "PostScan filer").grants.web;
    click_named(&ctx, &mut a, "Revoke: The web");
    settle(&ctx, &mut a);
    assert!(!web(&mut a), "taken at once");
    assert!(a.session.notices.last().is_some_and(|n| n.text == "Grant revoked: The web") && a.ui.toast_undo.is_some(), "said, with Undo");
    assert!(!has(&drawn_strings(&ctx, &mut a, size()), "Revoke: The web"));
    a.run("edit.undo", json!({}));
    settle(&ctx, &mut a);
    assert!(web(&mut a), "put back");
    click_named(&ctx, &mut a, "Forget: Always allowed: Moving messages");
    settle(&ctx, &mut a);
    assert!(a.session.prefs.ai.always.is_empty(), "forgotten");
    let said = a.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    assert!(said == "No longer always allowed: Moving messages" && a.ui.toast_undo.is_some(), "{said}");
    a.run("edit.undo", json!({}));
    assert_eq!(a.session.prefs.ai.always.len(), 1, "put back");
    // With nothing granted, the list says where grants are given.
    a.session.run("agent.revoke", &json!({"id": id, "kind": "web"})).unwrap();
    a.session.run("agent.revoke", &json!({"id": id, "kind": "always", "action": "moveMessages"})).unwrap();
    settle(&ctx, &mut a);
    assert!(drawn_strings(&ctx, &mut a, size()).iter().any(|x| x.starts_with("Nothing else is granted")));
    // The Assistant's are AI settings': nothing to revoke here.
    click_named(&ctx, &mut a, "Collapse");
    settle(&ctx, &mut a);
    pick(&ctx, &mut a, "Assistant, ");
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.name().is_some_and(|x| x.starts_with("Revoke"))));
}

/// What a model cost is written as money: two places, rounded, as the language writes numbers,
/// never the count of millionths kept (it read "0.928868").
#[test]
fn a_cost_is_written_as_money() {
    use crate::i18n::{Lang, money, set_current};
    set_current(Lang::EN);
    assert_eq!(money(928_868), "0.93");
    assert_eq!(money(0), "0.00");
    assert_eq!(money(4_000), "<0.01", "something, though it rounds to nothing");
    assert_eq!(money(5_000), "0.01");
    assert_eq!(money(1_234_500_000), "1,234.50");
    assert_eq!(money(u64::MAX).chars().filter(|c| *c == '.').count(), 1, "the most there is, still written");
    set_current(Lang::from_code("de").unwrap());
    assert_eq!((money(928_868), money(1_234_500_000)), ("0,93".to_string(), "1.234,50".to_string()));
    set_current(Lang::EN);
}

/// The editor and an agent's box in German and in the dark theme: every label in the window's
/// language, nothing past the window's edge.
#[test]
fn the_editor_and_the_box_read_in_german_and_in_the_dark() {
    for (dark, lang) in [(false, "en"), (true, "de")] {
        let (mut a, ctx) = ready_agents(&format!("agents-editor-look-{lang}"));
        tall();
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        a.run("ai.webFetch", json!({"on": true}));
        made(&mut a, "PostScan filer", json!({"grants": {"web": true}}));
        a.ui.assistant.expanded = true;
        a.ui.assistant.agents_open = true;
        settle(&ctx, &mut a);
        let said = |english: &'static str| crate::i18n::t(english).to_string();
        let (new, edit, revoke) = (said("New agent"), said("Edit agent"), said("Revoke"));
        assert_eq!(lang == "de", new != "New agent", "{lang}: translated");
        press(&ctx, &mut a, Role::Button, &new);
        let t = drawn_strings(&ctx, &mut a, size());
        for label in ["Name", "What it's for", "Instructions", "Model", "Tools", "Mail it may read", "Triggers", "Grants"] {
            assert!(has(&t, &said(label)), "{lang} {label}: {t:?}");
        }
        let within = |n: &Named| n.rect.is_none_or(|r| r.min.x >= 0.0 && r.max.x <= size().x);
        assert!(named(&ctx, &mut a, size()).iter().all(within), "{lang}: the editor within the window");
        a.ui.dialog = None;
        pick(&ctx, &mut a, "PostScan filer, ");
        settle(&ctx, &mut a);
        let names = named(&ctx, &mut a, size());
        assert!(names.iter().any(|n| n.name() == Some(edit.as_str())), "{lang}: {edit}");
        assert!(names.iter().any(|n| n.name().is_some_and(|x| x.starts_with(&format!("{revoke}: ")))), "{lang}: {revoke}");
        assert!(names.iter().all(within), "{lang}: the box within the window");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// An agent is shown from the command line by its name as by its id, its editor open over it
/// when asked (`--cmd 'ui.agents={"agent":"PostScan filer","edit":true}'`); the Assistant,
/// built in, has no editor.
#[test]
fn an_agents_editor_opens_from_the_command_line() {
    let (mut a, _ctx) = ready_agents("agents-editor-cmd");
    let id = made(&mut a, "PostScan filer", json!({}));
    a.open_agents(true);
    a.open_agent("PostScan filer", true);
    assert_eq!(a.ui.assistant.agents.board.open, Some(crate::panes::assistant::agents::Key::Agent(id.clone())));
    assert_eq!(form(&mut a).id.as_deref(), Some(id.as_str()));
    a.ui.dialog = None;
    a.open_agent("assistant", true);
    assert!(a.ui.dialog.is_none());
}
