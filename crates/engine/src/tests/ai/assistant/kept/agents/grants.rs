//! Grants per agent (design 5.1, 5.2, 5.5): settings say what exists, an agent's grants say
//! which of it that agent may use, and both must allow a use. A new agent is granted nothing;
//! each grant lets one thing and no other; a grant taken away stops the next tool call in the
//! middle of a reply; the Assistant, and an agent made for an automation kept before there were
//! agents, use whatever the settings allow, as they always did.

use std::path::{Path, PathBuf};

use super::editing::{kept, made};
use super::instances::begin;
use super::*;
use crate::allowing::AllowSource;
use crate::tests::ai::assistant::script::{results, scripts_on};
use mailcraft_model::{McpDone, McpTool, McpWork, ScriptHttp, WebHit};

/// An empty folder of the test's own, its path with links resolved (as the picker's is kept).
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-agent-grants-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

/// `dir` added to the folders MailCraft's AI may save into: its id.
fn save_folder(s: &mut Session, dir: &Path) -> String {
    let shown = s.run("ai.saveFolderAdd", &json!({"path": dir.to_string_lossy()})).unwrap();
    shown["folders"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string()
}

/// Web search and pages turned on in AI settings.
fn web_on(s: &mut Session) {
    s.run("ai.webSearch", &json!({"provider": "brave", "key": "bsk-test-key"})).unwrap();
    s.run("ai.webFetch", &json!({"on": true})).unwrap();
    s.take_jobs();
}

/// A notes server, on, with one tool that changes nothing.
fn notes_server(s: &mut Session) {
    let added = s.run("mcpServer.save", &json!({"name": "notes", "command": "notes-mcp", "on": true})).unwrap();
    let tool =
        McpTool { name: "find_note".into(), about: "Finds notes".into(), schema: json!({"type": "object"}), read_only: true, ..McpTool::default() };
    s.apply(Event::Mcp { done: McpDone::Listed { server: added["id"].as_str().unwrap().to_string(), tools: vec![tool], error: None } });
    s.take_jobs();
}

/// The jobs queued, and of each kind a grant lets: a web search's query, an MCP call's tool, a
/// script's request. The questions stay queued.
#[derive(Debug, Default, PartialEq)]
struct Went {
    searches: Vec<(u64, String)>,
    mcp: Vec<String>,
    requests: Vec<ScriptHttp>,
}

fn went(s: &mut Session) -> Went {
    let mut out = Went::default();
    for j in s.take_jobs() {
        match j {
            Job::Ai { work: AiWork::WebSearch { id, search } } => out.searches.push((id, search.query)),
            Job::Mcp { work: McpWork::Call { tool, .. } } => out.mcp.push(tool),
            Job::Ai { work: AiWork::ScriptHttp { request, .. } } => out.requests.push(request),
            other => s.jobs.push(other),
        }
    }
    out
}

/// The model's last answer in `chat` called `tools`: what it was given back for each, and the
/// question asked next (none while a call still waits).
fn called(s: &mut Session, q: u64, tools: &[(&str, Value)]) -> Option<(u64, Vec<mailcraft_model::AiToolResult>)> {
    calls(s, q, "", tools);
    let waiting = went(s);
    assert_eq!(waiting, Went::default(), "nothing went anywhere");
    let mut next = questions(s);
    (next.len() == 1).then(|| {
        let (q, put) = next.remove(0);
        (q, results(&put))
    })
}

/// A CSV file made in a chat.
fn sheet() -> (&'static str, Value) {
    (
        "make_file",
        json!({"name": "scans.csv", "format": "csv", "sheets": [{"name": "Scans", "columns": ["From", "Amount"], "rows": [["Print Shop", 12.5]]}]}),
    )
}

/// A new agent may save into no folder, though the settings hold one. Granted one folder, it's
/// told of that one and saves into it, and the other is refused by its name.
#[test]
fn an_agent_saves_only_into_the_folders_it_is_granted() {
    let mut s = ready("agents-grant-folders");
    let (scans, other) = (folder("scans"), folder("other"));
    let (scans_id, other_id) = (save_folder(&mut s, &scans), save_folder(&mut s, &other));
    let id = made(&mut s, "PostScan filer", json!({}));
    let chat = begin(&mut s, &id, "File the scans");
    let (q, _) = question(&mut s);
    assert!(s.assistant_tool(&chat, "save_to_folder").is_none(), "not offered with none granted");
    let (q, back) =
        called(&mut s, q, &[sheet(), ("save_to_folder", json!({"folder": scans_id, "files": [{"file": "f1", "path": "scans.csv"}]}))]).unwrap();
    assert!(back[1].error && back[1].content.contains("the agent PostScan filer isn't granted a folder to save files into"), "{}", back[1].content);
    assert!(!scans.join("scans.csv").exists());
    // Granted one: told of it alone, and saved there at the next call of the same reply.
    s.run("agent.grant", &json!({"id": id, "kind": "folder", "name": scans_id})).unwrap();
    let told = s.assistant_tool(&chat, "save_to_folder").expect("offered now").description;
    assert!(told.contains(&scans_id) && !told.contains(&other_id), "{told}");
    let files = |folder: &str| [("save_to_folder", json!({"folder": folder, "files": [{"file": "f1", "path": "scans.csv"}]}))];
    let (q, back) = called(&mut s, q, &files(&other_id)).unwrap();
    assert!(back[0].error && back[0].content.contains("the agent PostScan filer isn't granted the folder"), "{}", back[0].content);
    assert!(!other.join("scans.csv").exists());
    let (q, back) = called(&mut s, q, &files(&scans_id)).unwrap();
    assert!(!back[0].error && scans.join("scans.csv").exists(), "{}", back[0].content);
    // Taken away again, the next call of this reply is refused.
    s.run("agent.revoke", &json!({"id": id, "kind": "folder", "name": scans_id})).unwrap();
    let (_, back) = called(&mut s, q, &[("save_to_folder", json!({"folder": scans_id, "files": [{"file": "f1", "path": "again.csv"}]}))]).unwrap();
    assert!(back[0].error && !scans.join("again.csv").exists(), "{}", back[0].content);
    assert_eq!(kept(&mut s, &id).rev, 1, "a grant isn't part of what a reply goes by");
}

/// The web is used only by an agent granted it; taken away while a reply is under way, its
/// next search is refused, and the reply goes on.
#[test]
fn a_revoked_grant_stops_the_next_tool_call_mid_run() {
    let mut s = ready("agents-grant-web");
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    web_on(&mut s);
    let id = made(&mut s, "Researcher", json!({}));
    let chat = begin(&mut s, &id, "Find a storyboard checklist");
    let (q, _) = question(&mut s);
    assert!(s.assistant_tool(&chat, "web_search").is_none() && s.assistant_tool(&chat, "fetch_page").is_none());
    let (q, back) = called(&mut s, q, &[("web_search", json!({"query": "storyboard checklist"}))]).unwrap();
    assert!(back[0].error && back[0].content.contains("the agent Researcher isn't granted the web"), "{}", back[0].content);
    // Granted: the same reply's next search goes.
    s.run("agent.grant", &json!({"id": id, "kind": "web"})).unwrap();
    assert!(s.assistant_tool(&chat, "web_search").is_some());
    calls(&mut s, q, "", &[("web_search", json!({"query": "storyboard checklist"}))]);
    let searched = went(&mut s).searches;
    assert_eq!(searched.iter().map(|(_, query)| query.as_str()).collect::<Vec<_>>(), ["storyboard checklist"]);
    let hit = WebHit { title: "Checklist".into(), url: "https://example.org/1".into(), snippet: "What to look at".into() };
    s.apply(Event::Ai { done: AiDone::WebSearched { id: searched[0].0, result: Ok(vec![hit]) } });
    let (q, _) = question(&mut s);
    // Revoked in the middle of the reply: its next search, and its next page, go nowhere.
    s.run("agent.revoke", &json!({"id": id, "kind": "web"})).unwrap();
    let again = [("web_search", json!({"query": "shot list"})), ("fetch_page", json!({"url": "https://example.org/1"}))];
    let (q, back) = called(&mut s, q, &again).unwrap();
    assert!(back.iter().all(|r| r.error && r.content.contains("the agent Researcher isn't granted the web")), "{back:?}");
    answer(&mut s, q, "That's what I found.");
    let shown = chat_shown(&mut s, &chat);
    assert_eq!(shown["chat"]["agentRev"], 1);
    assert!(shown["chat"]["turns"].as_array().unwrap().iter().all(|t| t.get("agentChanged").is_none()), "its instructions didn't change");
}

/// A kept script's request goes, with a secret in it, only from a conversation of an agent
/// granted the web and that secret.
#[test]
fn an_agents_scripts_use_only_the_secrets_and_the_web_it_is_granted() {
    let mut s = ready("agents-grant-secrets");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    s.run("ai.secretSave", &json!({"name": "postscan", "hosts": ["api.postscan.example"], "value": "x".repeat(40)})).unwrap();
    let code = r#"let r = http(#{url: "https://api.postscan.example/v1/scans", headers: #{Authorization: "Bearer " + secret("postscan")}}); r.body"#;
    s.run("script.save", &json!({"name": "scans", "about": "Looks up scans", "code": code})).unwrap();
    s.take_jobs();
    let id = made(&mut s, "PostScan filer", json!({}));
    let chat = begin(&mut s, &id, "Look up the scans");
    let (q, _) = question(&mut s);
    let told = |s: &Session| s.assistant_tool(&chat, "run_script").map(|t| t.description).unwrap_or_default();
    assert!(!told(&s).contains("postscan"), "told of no secret it isn't granted: {}", told(&s));
    // Neither the secret nor the web.
    let (q, back) = called(&mut s, q, &[("scans", json!({}))]).unwrap();
    assert!(back[0].content.contains("the agent PostScan filer isn't granted a secret named postscan"), "{}", back[0].content);
    // The secret alone: the request still goes nowhere.
    s.run("agent.grant", &json!({"id": id, "kind": "secret", "name": "postscan"})).unwrap();
    let (q, back) = called(&mut s, q, &[("scans", json!({}))]).unwrap();
    assert!(back[0].content.contains("the agent PostScan filer isn't granted the web"), "{}", back[0].content);
    // Both: it goes, the secret named for the network layer to put in.
    s.run("agent.grant", &json!({"id": id, "kind": "web"})).unwrap();
    assert!(told(&s).contains("postscan"));
    calls(&mut s, q, "", &[("scans", json!({}))]);
    let requests = went(&mut s).requests;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].secrets.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(), ["postscan"]);
    // A name it isn't granted is refused the same whether or not such a secret is kept.
    let (_, grants) = (kept(&mut s, &id).name, kept(&mut s, &id).grants);
    assert_eq!(grants.secrets, Only::These(["postscan".to_string()].into()));
}

/// An MCP server is found and called only from a conversation of an agent granted it.
#[test]
fn an_agent_calls_only_the_mcp_servers_it_is_granted() {
    let mut s = ready("agents-grant-mcp");
    notes_server(&mut s);
    let id = made(&mut s, "Note taker", json!({}));
    let chat = begin(&mut s, &id, "What did I note?");
    let (q, _) = question(&mut s);
    assert!(s.assistant_tool(&chat, "call_mcp_tool").is_none(), "no server to call");
    let call = [("call_mcp_tool", json!({"server": "notes", "tool": "find_note", "args": {"words": "storyboard"}}))];
    let (q, back) = called(&mut s, q, &call).unwrap();
    assert!(back[0].error && back[0].content.contains("the agent Note taker isn't granted the MCP server notes"), "{}", back[0].content);
    s.run("agent.grant", &json!({"id": id, "kind": "mcp", "name": "notes"})).unwrap();
    assert!(s.assistant_tool(&chat, "call_mcp_tool").is_some());
    // Granted the server, its tool is still asked until the person always allows it for the
    // agent (fork issue 151).
    let tool = json!({"kind": "mcpTool", "server": "notes", "tool": "find_note"});
    s.run("assistant.allow", &json!({"action": tool, "accounts": "all", "source": {"kind": "agent", "id": id}})).unwrap();
    calls(&mut s, q, "", &call);
    assert_eq!(went(&mut s).mcp, ["find_note"]);
}

/// The Assistant, and an agent made for an automation kept before there were agents, use what
/// the settings allow, with nothing granted to either by hand.
#[test]
fn the_assistant_and_a_migrated_agent_use_what_the_settings_allow() {
    let mut s = ready("agents-grant-open");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    s.run("ai.secretSave", &json!({"name": "postscan", "hosts": ["api.postscan.example"], "value": "x".repeat(40)})).unwrap();
    web_on(&mut s);
    notes_server(&mut s);
    let dir = folder("open");
    let folder_id = save_folder(&mut s, &dir);
    s.run("automation.save", &json!({"name": "Morning digest", "job": "A digest", "when": {"kind": "daily", "at": "08:00"}})).unwrap();
    assert_eq!(named(&mut s, "Morning digest").grants, Grants::open());
    let own = send(&mut s, None, "File the scans");
    let run = s.run("automation.run", &json!({"name": "Morning digest"})).unwrap()["chat"].as_str().unwrap().to_string();
    s.take_jobs();
    for chat in [&own, &run] {
        let names: Vec<String> = s.assistant_tools(chat).into_iter().map(|t| t.name).collect();
        for tool in ["save_to_folder", "web_search", "fetch_page", "call_mcp_tool", "run_script"] {
            assert!(names.iter().any(|n| n == tool), "{tool} in {chat}: {names:?}");
        }
        assert!(s.assistant_tool(chat, "save_to_folder").unwrap().description.contains(&folder_id));
        assert!(s.assistant_tool(chat, "run_script").unwrap().description.contains("postscan"));
    }
}

/// A rule made in an agent's conversation is that agent's: it covers that agent's
/// conversations and no other's, nor the Assistant's chats.
#[test]
fn an_always_allow_rule_of_an_agent_covers_its_conversations_alone() {
    let mut s = ready("agents-grant-always");
    let (filer, other) = (made(&mut s, "PostScan filer", json!({})), made(&mut s, "Invoices", json!({})));
    let flag = |s: &mut Session, chat: &str| {
        let (q, _) = question(s);
        calls(s, q, "", &[("mark_messages", json!({"ids": [name_of(&id_of(s, STORYBOARD))], "flagged": true}))]);
        chat_shown(s, chat)["chat"]["runs"].as_array().unwrap().last().unwrap().clone()
    };
    // Asked the first time; approved with Always allow, the rule is the agent's.
    let first = begin(&mut s, &filer, "Flag the storyboard mail");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let run = flag(&mut s, &first);
    assert_eq!(run["state"], "proposed", "{run}");
    s.run("assistant.decide", &json!({"chat": first, "call": run["call"], "approve": true, "always": true})).unwrap();
    let rules: Vec<AllowSource> = s.prefs.ai.always.iter().map(|r| r.source.clone()).collect();
    assert_eq!(rules, [AllowSource::Agent { id: filer.clone() }]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Flagged.");
    // Its next conversation: made at once, with Undo.
    let found = |s: &mut Session| {
        let (q, _) = question(s);
        calls(s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    };
    let second = begin(&mut s, &filer, "Flag it again");
    found(&mut s);
    let run = flag(&mut s, &second);
    assert_eq!((run["state"].clone(), run["byAlways"].clone()), (json!("done"), json!(true)), "{run}");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Flagged.");
    // Another agent's, and the Assistant's: asked.
    for agent in [Some(other.as_str()), None] {
        let chat = match agent {
            Some(id) => begin(&mut s, id, "Flag the storyboard mail"),
            None => send(&mut s, None, "Flag the storyboard mail"),
        };
        found(&mut s);
        let run = flag(&mut s, &chat);
        assert_eq!(run["state"], "proposed", "{chat}: {run}");
        s.run("assistant.decide", &json!({"chat": chat, "call": run["call"], "approve": false})).unwrap();
        let (q, _) = question(&mut s);
        answer(&mut s, q, "Left as it was.");
    }
    // A rule for an agent there isn't, or for the Assistant by that scope, is refused.
    for source in [json!({"kind": "agent", "id": "a9"}), json!({"kind": "agent", "id": "assistant"})] {
        let refused = s.run("assistant.allow", &json!({"action": "flag", "accounts": ["sample"], "source": source}));
        assert!(matches!(refused, Err(CmdError::Params(_))), "{refused:?}");
    }
}

/// A run that arriving mail started gets none of what its agent is granted, as before there
/// were agents: no folder, no web, no secret, and no change made unasked.
#[test]
fn a_run_arriving_mail_started_uses_none_of_its_agents_grants() {
    let mut s = ready("agents-grant-mail");
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    web_on(&mut s);
    let dir = folder("mail");
    let folder_id = save_folder(&mut s, &dir);
    let id = made(&mut s, "PostScan filer", json!({"grants": {"web": true, "folders": [folder_id]}}));
    s.run("automation.save", &json!({"name": "Scans in", "job": "File it", "when": {"kind": "arrives"}, "agent": id})).unwrap();
    s.run("assistant.allow", &json!({"action": "flag", "accounts": ["sample"], "source": {"kind": "agent", "id": id}})).unwrap();
    super::super::super::automations::arrives(&mut s, 900, "Scan of a letter");
    let (q, _) = question(&mut s);
    let run = automation(&mut s, "Scans in")["last"]["chat"].as_str().unwrap().to_string();
    assert!(s.assistant_tool(&run, "web_search").is_none() && s.assistant_tool(&run, "save_to_folder").is_none());
    let (_, back) = called(&mut s, q, &[("web_search", json!({"query": "letter"}))]).unwrap();
    assert!(back[0].error && back[0].content.contains("arriving mail"), "{}", back[0].content);
}

/// A grant taken away is put back by Undo, as it was (whatever the settings allow stays so);
/// the same for a rule of what an agent is always allowed. Undo that gives an agent something
/// back is the person's alone: an outside agent's is refused, and the grant stays taken.
#[test]
fn a_revoked_grant_is_put_back_by_the_persons_undo_alone() {
    let mut s = ready("agents-grant-undo");
    web_on(&mut s);
    let (first, second) = (folder("undo-1"), folder("undo-2"));
    let (first_id, second_id) = (save_folder(&mut s, &first), save_folder(&mut s, &second));
    let id = made(&mut s, "PostScan filer", json!({"grants": {"folders": "all", "web": true}}));
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    // One folder of whatever the settings allow: the others that are there now stay.
    s.run("agent.revoke", &json!({"id": id, "kind": "folder", "name": first_id})).unwrap();
    assert_eq!(kept(&mut s, &id).grants.folders, Only::These([second_id.clone()].into()));
    // An outside agent's Undo gives nothing back.
    let refused = s.run_for_agent("edit.undo", &json!({})).unwrap_err();
    assert!(matches!(&refused, CmdError::Disabled(why) if why.contains("only the person gives it back")), "{refused}");
    assert_eq!(kept(&mut s, &id).grants.folders, Only::These([second_id].into()));
    // The person's does, as it was.
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(kept(&mut s, &id).grants.folders, Only::All);
    s.run("agent.revoke", &json!({"id": id, "kind": "web"})).unwrap();
    assert!(!kept(&mut s, &id).grants.web);
    s.run("edit.undo", &json!({})).unwrap();
    assert!(kept(&mut s, &id).grants.web);
    // What it's always allowed: forgotten, and put back with the accounts and the day it had.
    s.run("assistant.allow", &json!({"action": "flag", "accounts": ["sample"], "source": {"kind": "agent", "id": id}})).unwrap();
    let rules = s.prefs.ai.always.clone();
    let forgotten = s.run("agent.revoke", &json!({"id": id, "kind": "always", "action": "flag"})).unwrap();
    assert_eq!(forgotten, json!({"id": id, "revoked": true}));
    assert!(s.prefs.ai.always.is_empty());
    assert_eq!(s.run("agent.revoke", &json!({"id": id, "kind": "always", "action": "flag"})).unwrap()["revoked"], false, "none left");
    assert!(s.run_for_agent("edit.undo", &json!({})).is_err());
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(s.prefs.ai.always, rules);
    // An agent deleted since: nothing to give back to.
    s.run("agent.revoke", &json!({"id": id, "kind": "web"})).unwrap();
    s.run("agent.delete", &json!({"id": id})).unwrap();
    assert!(matches!(s.run("edit.undo", &json!({})), Err(CmdError::Failed(_))));
    // MailCraft's own assistant never reaches Undo.
    assert!(s.assistant_exposed("edit.undo", &json!({})).is_err());
}

/// Filing documents as messages is a change to a mailbox, so it follows its agent as the other
/// changes do: only into an account the agent reads, never by an agent that only reads, and
/// made unasked where a rule of that agent covers filing.
#[test]
fn filing_documents_follows_its_agents_accounts_tools_and_rules() {
    let mut s = ready("agents-grant-filing");
    let work = super::instances::work_account(&mut s);
    let id = made(&mut s, "PostScan filer", json!({}));
    let letter = |account: &str| {
        let item = json!({"file": "f1", "subject": "Statement", "date": "2026-10-09", "id": "197299", "text": "Scanned on arrival."});
        ("file_as_message", json!({"account": account, "folder": "inbox", "source": "PostScan Mail", "items": [item]}))
    };
    let run = |s: &mut Session, chat: &str| chat_shown(s, chat)["chat"]["runs"].as_array().unwrap().last().unwrap().clone();
    let chat = begin(&mut s, &id, "File the scans");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[sheet()]);
    // An account it doesn't read: refused, said of the agent.
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[letter(&work)]);
    let refused = run(&mut s, &chat);
    assert_eq!(refused["state"], "failed", "{refused}");
    assert!(refused["result"].as_str().unwrap().contains("the agent PostScan filer may not read account"), "{refused}");
    // One it reads: proposed; under a rule of the agent's for filing, made at once.
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[letter("sample")]);
    let proposed = run(&mut s, &chat);
    assert_eq!(proposed["state"], "proposed", "{proposed}");
    s.run("assistant.decide", &json!({"chat": chat, "call": proposed["call"], "approve": false})).unwrap();
    s.run("assistant.allow", &json!({"action": "fileDocuments", "accounts": ["sample"], "source": {"kind": "agent", "id": id}})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[letter("sample")]);
    let made_now = run(&mut s, &chat);
    assert_eq!((made_now["state"].clone(), made_now["byAlways"].clone()), (json!("done"), json!(true)), "{made_now}");
    // Its tools narrowed to reading: at its next reply, filing is refused whatever it names.
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Filed.");
    s.run("agent.save", &json!({"id": id, "tools": "reads"})).unwrap();
    send(&mut s, Some(&chat), "File it again");
    let (q, _) = question(&mut s);
    assert!(s.assistant_tool(&chat, "file_as_message").is_none());
    calls(&mut s, q, "", &[letter("sample")]);
    let refused = run(&mut s, &chat);
    assert!(refused["state"] == "failed" && refused["result"].as_str().unwrap().contains("the agent PostScan filer only reads"), "{refused}");
}
