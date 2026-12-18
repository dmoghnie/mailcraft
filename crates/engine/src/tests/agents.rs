//! Issue #255: what AI agents read here (`crate::agents`), from the sample mailbox. Nothing of it
//! changes anything: the window's folder, list, search and reading pane stay, no message is
//! marked read, and nothing is asked of a server. And what they're still asked about (issue
//! #281) where the session decides it.

use super::*;

/// What the window shows, and whether each Inbox message is read: what reading must not change.
fn shown(s: &mut Session) -> (Option<(String, SearchScope)>, Vec<String>, Vec<mailcraft_model::MessageKey>, Option<String>, Vec<bool>) {
    let list = s.list.iter().map(|m| m.key.to_id()).collect();
    let seen = s.folder_state("sample", "INBOX").messages.iter().map(|m| m.flags.seen).collect();
    (s.search.clone(), list, s.selection.clone(), s.reading.as_ref().map(|r| r.key.to_id()), seen)
}

#[test]
fn agents_read_without_changing_anything() {
    let mut s = sample_session("agents-read");
    s.run("folder.open", &json!({"account": "sample", "folder": "Projects"})).unwrap();
    let before = shown(&mut s);
    s.take_jobs();

    let accounts = s.agent_read("list_accounts", &json!({})).unwrap();
    let folders = accounts["accounts"][0]["folders"].as_array().unwrap();
    assert!(folders.iter().any(|f| f["path"] == "INBOX" && f["role"] == "inbox"), "{accounts}");

    let inbox = s.agent_read("list_messages", &json!({"limit": 3})).unwrap();
    assert_eq!((inbox["folder"].as_str(), inbox["messages"].as_array().map(Vec::len)), (Some("INBOX"), Some(3)), "{inbox}");
    let dates: Vec<i64> = inbox["messages"].as_array().unwrap().iter().map(|m| m["date"].as_i64().unwrap()).collect();
    assert!(dates.windows(2).all(|w| w[0] >= w[1]), "newest first: {dates:?}");

    // Found by its sender, and by a word only its text has.
    let by_sender = s.agent_read("search_mail", &json!({"query": "from:ana"})).unwrap();
    assert!(by_sender["messages"].as_array().unwrap().iter().any(|m| m["subject"] == "Sound mix, version 3"), "{by_sender}");
    let by_text = s.agent_read("search_mail", &json!({"query": "ambience"})).unwrap();
    let [hit] = by_text["messages"].as_array().unwrap().as_slice() else { panic!("{by_text}") };
    assert!(by_text["textsRead"].as_u64().unwrap() > 0, "{by_text}");
    let key = hit["key"].as_str().unwrap().to_string();
    assert_eq!(hit["unread"], true);

    let message = s.agent_read("read_message", &json!({"key": key})).unwrap();
    assert!(message["text"].as_str().unwrap().contains("rain ambience"), "{message}");
    assert_eq!((message["downloaded"].as_bool(), message["attachments"][0]["name"].as_str()), (Some(true), Some("invite.ics")));
    assert_eq!(message["unread"], true, "still unread");

    let people = s.agent_read("find_people", &json!({"query": "zo"})).unwrap();
    assert_eq!(people["people"][0]["email"], "zoe@studio.example", "{people}");
    let zoe = s.agent_read("everything_with", &json!({"email": "zoe@studio.example"})).unwrap();
    assert!(zoe["messages"].as_u64().unwrap() > 0 && !zoe["conversations"].as_array().unwrap().is_empty(), "{zoe}");

    let tasks = s.agent_read("list_tasks", &json!({})).unwrap();
    assert!(tasks["tasks"].as_array().unwrap().iter().any(|t| t["title"] == "Book the sound stage"), "{tasks}");
    let day = |t: i64| {
        let (y, m, d) = mailcraft_model::dates::civil_from_days(s.clock.local_day(t));
        format!("{y:04}-{m:02}-{d:02}")
    };
    let (from, to) = (day(NOW), day(NOW + 3 * 86_400));
    let events = s.agent_read("list_events", &json!({"from": from, "to": to})).unwrap();
    let mix = events["events"].as_array().unwrap().iter().find(|e| e["title"] == "Sound mix playback").expect("the sample's meeting");
    assert!(mix["guests"].as_array().is_some_and(|g| !g.is_empty()) && mix["yourAnswer"].is_string(), "{mix}");
    // Its calendar by name, and by the id the calendar's commands take (issue #280): the id its
    // event is kept in, not a name a command would take too.
    let kept = s.find_event(mix["uid"].as_str().unwrap()).map(|(_, e)| e.calendar.clone());
    assert_eq!(mix["calendarId"].as_str(), kept.as_deref(), "{mix}");
    assert_ne!(mix["calendarId"], mix["calendar"], "{mix}");
    assert!(s.run("calendar.show", &json!({"account": mix["account"], "calendar": mix["calendarId"], "shown": true})).is_ok(), "{mix}");

    assert_eq!(shown(&mut s), before, "the window as it was, the mail as unread as it was");
    assert!(s.take_jobs().is_empty(), "nothing asked of a server");
}

#[test]
fn what_agents_ask_wrongly_is_said() {
    let mut s = sample_session("agents-wrong");
    for (tool, args) in [
        ("no_such_tool", json!({})),
        ("read_message", json!({"key": "not a key"})),
        ("read_message", json!({})),
        ("search_mail", json!({"query": "  "})),
        ("search_mail", json!({"query": "x", "folder": "INBOX"})),
        ("list_messages", json!({"account": "nobody"})),
        ("list_messages", json!({"folder": "No such folder"})),
        ("list_events", json!({"from": "yesterday"})),
        ("list_events", json!({"from": "2026-12-01", "to": "2026-11-01"})),
        ("list_events", json!({"from": "2026-01-01", "to": "2027-06-01"})),
        ("everything_with", json!({"email": "not an address"})),
    ] {
        assert!(s.agent_read(tool, &args).is_err(), "{tool} {args}");
    }
    // Numbers past the most are the most; junk where a number goes is the default.
    let r = s.agent_read("list_messages", &json!({"limit": 1_000_000, "offset": -4})).unwrap();
    assert!(r["messages"].as_array().unwrap().len() <= crate::agents::MESSAGES_MAX);
    // Every tool listed, read only, with a schema of its arguments.
    let tools = crate::agents::agent_tool_list();
    assert_eq!(tools.len(), crate::agents::AGENT_TOOLS.len());
    assert!(tools.iter().all(|t| t["annotations"]["readOnlyHint"] == true && t["inputSchema"]["type"] == "object"));
}

/// Looking someone up asks no organisation's directory (an Exchange account's): what agents read
/// is asked of no server, whatever they look for.
#[test]
fn agents_ask_no_directory_for_people() {
    let mut s = sample_session("agents-directory");
    s.run("account.add", &json!({"email": "riley@contoso.example", "password": "pw", "username": "CONTOSO\\riley", "ews": "mail.contoso.example"}))
        .unwrap();
    s.take_jobs();
    for q in ["zoe", "Morgan Lee", "ana@soundlab.example"] {
        s.agent_read("find_people", &json!({"query": q})).unwrap();
    }
    let asked: Vec<String> = s.take_jobs().iter().map(|j| format!("{j:?}")).filter(|j| j.contains("SearchDirectory")).collect();
    assert!(asked.is_empty(), "{asked:?}");
    // The window's own suggestions still ask it, as they did.
    s.suggest_contacts("Morgan Lee", 10);
    assert!(s.take_jobs().iter().any(|j| format!("{j:?}").contains("SearchDirectory")));
}

/// An account kept from agents (File › Options › AI agents) is left out of all they read, as if
/// it weren't there, and a command naming it isn't run. Commands at all only once the user lets
/// agents ask to run them: until then they read.
#[test]
fn an_account_kept_from_agents_is_left_out_of_all_they_read() {
    let mut s = sample_session("agents-kept");
    let other = s.run("account.add", &json!({"email": "riley@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let inbox = s.agent_read("list_messages", &json!({"account": "sample"})).unwrap();
    let key = inbox["messages"][0]["key"].as_str().unwrap().to_string();
    let day = |t: i64| {
        let (y, m, d) = mailcraft_model::dates::civil_from_days(s.clock.local_day(t));
        format!("{y:04}-{m:02}-{d:02}")
    };
    let week = json!({"from": day(NOW), "to": day(NOW + 6 * 86_400)});
    assert!(!s.agent_read("list_events", &week).unwrap()["events"].as_array().unwrap().is_empty());
    // Read only first: no command, whatever it is.
    let read_only = s.agent_may_run("view.mail", &json!({})).unwrap_err();
    assert!(read_only.contains("read only"), "{read_only}");

    s.run("options.agentsAccount", &json!({"account": "sample", "on": false})).unwrap();
    let accounts = s.agent_read("list_accounts", &json!({})).unwrap();
    let ids: Vec<&str> = accounts["accounts"].as_array().unwrap().iter().filter_map(|a| a["account"].as_str()).collect();
    assert_eq!(ids, [other.as_str()]);
    assert!(s.agent_read("list_messages", &json!({"account": "sample"})).unwrap_err().contains("no account"));
    assert!(s.agent_read("search_mail", &json!({"query": "x", "account": "sample"})).is_err());
    assert!(s.agent_read("read_message", &json!({"key": key})).is_err());
    for q in ["from:ana", "ambience"] {
        assert_eq!(s.agent_read("search_mail", &json!({"query": q})).unwrap()["found"], 0, "{q}");
    }
    assert!(s.agent_read("list_events", &week).unwrap()["events"].as_array().unwrap().is_empty());
    assert!(s.agent_read("list_tasks", &json!({"done": true})).unwrap()["tasks"].as_array().unwrap().is_empty());
    let people = s.agent_read("find_people", &json!({"query": "zo"})).unwrap();
    assert!(!people.to_string().contains("studio.example"), "{people}");
    let zoe = s.agent_read("everything_with", &json!({"email": "zoe@studio.example"})).unwrap();
    assert_eq!(zoe["messages"], 0, "{zoe}");
    for part in ["conversations", "files", "links", "meetings", "people"] {
        assert!(zoe[part].as_array().unwrap().is_empty(), "{part}: {zoe}");
    }

    // Let ask to run commands: one naming the account kept, anywhere in its params, isn't.
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    assert!(s.agent_may_run("view.mail", &json!({})).is_ok());
    for params in [json!({"keys": [key]}), json!({"account": "sample"}), json!({"deep": [{"x": {"key": "sample:1:1:INBOX"}}]})] {
        let refused = s.agent_may_run("mail.flag", &params).unwrap_err();
        assert!(refused.contains("kept from AI agents"), "{params}: {refused}");
    }
    assert!(s.agent_may_run("mail.flag", &json!({"note": "sampled"})).is_ok(), "a word that only starts like it");
    // A reminder's key names its account before a bar.
    assert!(s.agent_may_run("reminders.dismiss", &json!({"key": "sample|standup|1795000000"})).is_err());

    // Read again once let back in; an account there isn't can't be kept.
    s.run("options.agentsAccount", &json!({"account": "sample"})).unwrap();
    assert!(s.agent_read("search_mail", &json!({"query": "from:ana"})).unwrap()["found"].as_u64().unwrap() > 0);
    assert!(s.run("options.agentsAccount", &json!({"account": "nobody", "on": false})).is_err());
    assert!(s.prefs.agents_hidden.is_empty());
}

/// Issue #255: a command that acts on the selection takes the messages to act on (`keys`), as an
/// agent can't click: they're selected first, as clicks would. Only from the list shown; none, or
/// one not there, is refused with nothing done. The command list says which take them.
#[test]
fn a_selection_command_takes_the_messages_named() {
    let mut s = sample_session("agents-keys");
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.selection.clear();
    let keys: Vec<String> = s.list.iter().take(2).map(|m| m.key.to_id()).collect();
    let before = s.list.len();
    assert!(matches!(s.run("mail.delete", &json!({})), Err(CmdError::Disabled(_))), "nothing selected, none named");
    assert!(matches!(s.run("mail.delete", &json!({"keys": []})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("mail.delete", &json!({"keys": ["sample:1:999999:INBOX"]})), Err(CmdError::Params(_))), "not in the list");
    assert_eq!(s.list.len(), before, "nothing deleted");
    s.run("mail.delete", &json!({"keys": keys})).unwrap();
    assert_eq!(s.list.len(), before - 2);
    assert!(!s.list.iter().any(|m| keys.contains(&m.key.to_id())), "those two");
    let listed = s.registry().describe();
    let said = |id: &str| listed.as_array().unwrap().iter().find(|c| c["id"] == id).map(|c| c.get("keys").is_some());
    assert_eq!((said("mail.delete"), said("mail.flag"), said("mail.new")), (Some(true), Some(true), Some(false)));
}

/// Issue #281: a meeting deleted with `notify: false` runs without asking only when nothing tells
/// its guests: not Exchange's server (through Graph), nor a CalDAV server that schedules a meeting
/// it wasn't told MailCraft does, as it cancels it for the organizer.
#[test]
fn deleting_without_telling_is_asked_when_the_server_tells() {
    let mut s = Session::open(Some(temp("agents-notify")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let cal = "https://dav.example.org/cal/riley/";
    let person = |email: &str| mailcraft_model::ical::Attendee { email: email.into(), ..Default::default() };
    let p = s.pim_mut(&id);
    p.calendars.push(mailcraft_model::pim::CalendarInfo { id: cal.into(), name: "Calendar".into(), ..Default::default() });
    p.events.push(mailcraft_model::pim::StoredEvent {
        calendar: cal.into(),
        href: format!("{cal}review.ics"),
        event: mailcraft_model::ical::CalEvent {
            uid: "review".into(),
            summary: "Review".into(),
            start: NOW + 3600,
            end: NOW + 7200,
            organizer: Some(person("riley@studio.example")),
            attendees: vec![person("guest@example.org")],
            ..Default::default()
        },
        ..Default::default()
    });
    let asks = |s: &Session, params: Value| s.registry().get("event.delete").and_then(|c| c.asks).expect("marked")(s, &params);
    let quietly = json!({"uid": "review", "notify": false});
    assert!(asks(&s, json!({"uid": "review"})), "MailCraft tells them");
    assert!(!asks(&s, quietly.clone()), "nobody tells them");
    s.pim.get_mut(&id).unwrap().auto_schedule = true;
    assert!(asks(&s, quietly.clone()), "a server that schedules it cancels it itself");
    s.pim.get_mut(&id).unwrap().events[0].event.client_scheduled = true;
    assert!(!asks(&s, quietly.clone()), "one MailCraft schedules: the server leaves it to MailCraft");
    s.accounts.iter_mut().filter(|a| a.config.id == id).for_each(|a| a.config.graph = Some("https://graph.microsoft.com/v1.0".into()));
    assert!(asks(&s, quietly), "Exchange tells them itself");
}

/// Gap 16: an organisation's profile that names the domains agents may reach keeps every other
/// account from them, everywhere the person's own setting is checked, as if they'd turned it off;
/// the person can't turn it on, and can still keep their other accounts from agents.
#[test]
fn an_organisation_keeps_accounts_outside_its_domains_from_agents() {
    let mut s = sample_session("agents-org-domains");
    let other =
        s.run("account.add", &json!({"email": "riley@mail.other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let key = s.agent_read("list_messages", &json!({"account": "sample"})).unwrap()["messages"][0]["key"].as_str().unwrap().to_string();
    let org = |v: Value| crate::policy::Organisation::from_sources(vec![("test".into(), v, true)]);

    // A profile without a list changes nothing.
    s.set_organisation(org(json!({"organisation": "Other"})));
    assert!(!s.agent_read("list_tasks", &json!({"done": true})).unwrap()["tasks"].as_array().unwrap().is_empty());
    assert!(s.agents_kept().is_empty() && s.agent_sees("sample") && s.agent_sees(&other));

    // Its domain exactly: the subdomain's account is kept too, the sample's (studio.example) is.
    s.set_organisation(org(json!({"agents": {"domains": ["OTHER.example"]}})));
    assert_eq!(s.agents_kept(), ["sample".to_string(), other.clone()]);
    s.set_organisation(org(json!({"agents": {"domains": ["other.example"], "subdomains": true}})));
    assert!(s.org_keeps_from_agents("sample") && !s.org_keeps_from_agents(&other));
    assert_eq!(s.agents_kept(), ["sample"]);
    assert!(s.prefs.agents_hidden.is_empty(), "the person's own setting isn't changed");

    // Left out of all agents read, as an account the person turned off is.
    let ids: Vec<String> = s.agent_read("list_accounts", &json!({})).unwrap()["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["account"].as_str().map(String::from))
        .collect();
    assert_eq!(ids, [other.as_str()]);
    assert!(s.agent_read("list_messages", &json!({"account": "sample"})).unwrap_err().contains("no account"));
    assert!(s.agent_read("read_message", &json!({"key": key})).is_err());
    assert_eq!(s.agent_read("search_mail", &json!({"query": "from:ana"})).unwrap()["found"], 0);
    assert!(s.agent_read("list_tasks", &json!({"done": true})).unwrap()["tasks"].as_array().unwrap().is_empty());
    let (y, m, d) = mailcraft_model::dates::civil_from_days(s.clock.local_day(NOW));
    let (y2, m2, d2) = mailcraft_model::dates::civil_from_days(s.clock.local_day(NOW + 6 * 86_400));
    let week = json!({"from": format!("{y:04}-{m:02}-{d:02}"), "to": format!("{y2:04}-{m2:02}-{d2:02}")});
    assert!(s.agent_read("list_events", &week).unwrap()["events"].as_array().unwrap().is_empty());
    let people = s.agent_read("find_people", &json!({"query": "zo"})).unwrap();
    assert!(!people.to_string().contains("studio.example"), "{people}");
    assert_eq!(s.agent_read("everything_with", &json!({"email": "zoe@studio.example"})).unwrap()["messages"], 0);

    // No command naming it, nor the activity record that could; not turned on by the person.
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    assert!(s.agent_may_run("mail.flag", &json!({"keys": [key]})).unwrap_err().contains("kept from AI agents"));
    assert!(s.agent_command("ai.log").is_err());
    // Nor the standing instructions, which hold the kept account's own: changing them shows
    // them all as well.
    s.run("ai.setInstructions", &json!({"text": "Quote the order number.", "account": "sample"})).unwrap();
    for id in ["ai.instructions", "ai.setInstructions"] {
        assert!(s.agent_command(id).is_err(), "{id}");
        assert!(s.agent_may_run(id, &json!({"text": "x"})).is_err(), "{id}");
    }
    let refused = s.run("options.agentsAccount", &json!({"account": "sample", "on": true})).unwrap_err().to_string();
    assert!(refused.contains(crate::KEPT_BY_ORGANISATION), "{refused}");
    assert!(s.prefs.agents_hidden.is_empty());

    // Within what it allows, the person keeps their own accounts from agents as before.
    s.run("options.agentsAccount", &json!({"account": other, "on": false})).unwrap();
    assert!(!s.agent_sees(&other) && s.agent_read("list_accounts", &json!({})).unwrap()["accounts"].as_array().unwrap().is_empty());
    s.run("options.agentsAccount", &json!({"account": other, "on": true})).unwrap();
    assert!(s.agent_sees(&other));

    // Without the profile, the account is the agents' again.
    s.set_organisation(crate::policy::Organisation::default());
    assert!(s.agent_sees("sample") && s.agent_read("list_messages", &json!({"account": "sample"})).is_ok());
}

/// A data folder of one account whose Inbox holds `count` downloaded messages, the oldest first
/// (`uid` 1 the oldest); the oldest alone says "zeppelin" in its text.
fn many_messages(count: u32) -> (Store, mailcraft_store::FolderState) {
    let store = Store::memory();
    store.save_accounts(&[mailcraft_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    let inbox =
        mailcraft_model::Folder { account: "a1".into(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    store.save_folders("a1", &[inbox]).unwrap();
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    st.validity = 1;
    for uid in 1..=count {
        let key = mailcraft_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
        let word = if uid == 1 { "zeppelin" } else { "storyboard" };
        let raw = format!("From: ana@studio.example\r\nSubject: Report {uid}\r\n\r\nThe {word} is ready.\r\n");
        store.write_body(&key, raw.as_bytes()).unwrap();
        let date = NOW - i64::from(count - uid) * 60;
        st.messages.push(mailcraft_model::Summary { key, subject: format!("Report {uid}"), date, ..Default::default() }.into());
    }
    store.save_folder("a1", "INBOX", &st).unwrap();
    (store, st)
}

/// Gap 16: with MailCraft closed, an agent's search reads the account's whole search index, not
/// the text of the newest thousand messages: a word only the oldest of 1,500 has is found, and
/// no message's text is read. An index that's out of date, or missing, is said, and what it
/// doesn't have is read from its text as before.
#[test]
fn a_search_with_mailcraft_closed_reads_the_whole_index() {
    let (store, mut st) = many_messages(1_500);
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    // No index yet: the newest thousand's text, and that said.
    let without = s.agent_read_here("search_mail", &json!({"query": "zeppelin"})).unwrap();
    assert_eq!((without["found"].as_u64(), without["textsNotRead"].as_u64()), (Some(0), Some(500)), "{without}");
    assert_eq!(without["searchIndex"]["accountsWithout"], json!(["a1"]), "{without}");
    assert!(without["note"].as_str().is_some_and(|n| n.contains("No search index")), "{without}");

    crate::sample::big::index(&store, "a1").unwrap();
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    // In the open window, as before: the thousand newest messages' text only.
    let window = s.agent_read("search_mail", &json!({"query": "zeppelin"})).unwrap();
    assert_eq!((window["found"].as_u64(), window["textsRead"].as_u64()), (Some(0), Some(1_000)), "{window}");
    assert!(window.get("searchIndex").is_none());
    let found = s.agent_read_here("search_mail", &json!({"query": "zeppelin"})).unwrap();
    assert_eq!(found["messages"][0]["subject"], "Report 1", "{found}");
    assert_eq!((found["found"].as_u64(), found["textsRead"].as_u64(), found["textsNotRead"].as_u64()), (Some(1), Some(0), Some(0)), "{found}");
    assert_eq!(found["searchIndex"], json!({"read": true, "accountsWithout": [], "notIndexed": 0}));
    assert!(found.get("note").is_none(), "{found}");
    let every = s.agent_read_here("search_mail", &json!({"query": "storyboard", "limit": 1})).unwrap();
    assert_eq!(every["found"], 1_499, "every message the index has: {every}");

    // A message that came after the index was last brought up to date.
    let key = mailcraft_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1_501 };
    store.write_body(&key, b"From: ana@studio.example\r\nSubject: Late\r\n\r\nAnother zeppelin.\r\n").unwrap();
    st.messages.push(mailcraft_model::Summary { key, subject: "Late".into(), date: NOW + 60, ..Default::default() }.into());
    store.save_folder("a1", "INBOX", &st).unwrap();
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let behind = s.agent_read_here("search_mail", &json!({"query": "zeppelin"})).unwrap();
    assert_eq!((behind["found"].as_u64(), behind["textsRead"].as_u64()), (Some(2), Some(1)), "{behind}");
    assert_eq!(behind["searchIndex"]["notIndexed"], 1, "{behind}");
    assert!(behind["note"].as_str().is_some_and(|n| n.contains("out of date")), "{behind}");
}
