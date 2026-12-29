//! MailCraft's AI using the person's Chrome (owner decisions of 20 and 21 December 2026): the
//! chat holding a Chrome connection (`window/chrome.rs`) lists its HTTPS tabs, opens a page in a
//! new one, takes a tab's page map and acts by its refs, waits for the page (`chrome/page.rs`),
//! reads and goes to pages in one, and downloads files into the chat or uploads the chat's files
//! there (`chrome/files.rs`), and submits forms as AI settings say (`chrome/forms.rs`), through
//! these tools. The first time a chat
//! uses a site (host), the person approves it on a card; after that the chat uses it unasked
//! until the connection ends or moves to another chat. An approved site is never an Always
//! allow rule (`changes/allowing.rs`). Never in a run arriving mail started, nor by a helper,
//! nor under a skill that only reads; never on a domain blocked in AI settings; and, as the web's
//! tools (`web.rs`), never in a chat holding mail of an account not let go to any model, or any
//! mail at all while only local models may be asked. What a page holds comes back fenced off as
//! data. The record keeps the site, what for, sizes and how it went: never an address's path, a
//! selector or a page.

use std::collections::{BTreeMap, HashMap};

use mailcraft_model::job::{BrowserTarget, ChromeOp, chrome_site};
use mailcraft_model::{AiTool, AiToolCall, ScriptHttp};
use serde_json::{Value, json};

use super::super::*;
use super::Outcome;
use crate::{AiReach, Session};

mod came;
mod files;
mod forms;
mod page;
mod said;

use files::{CHROME_DOWNLOAD, CHROME_UPLOAD, UPLOADS_WAITING_MOST};
use page::{CHROME_KEY, CHROME_SELECT, CHROME_SNAPSHOT, CHROME_TYPE, CHROME_WAIT};

/// The tools' names.
pub(in crate::session::ai::assistant) const CHROME_TABS: &str = "chrome_tabs";
pub(in crate::session::ai::assistant) const CHROME_OPEN: &str = "chrome_open";
pub(in crate::session::ai::assistant) const CHROME_READ: &str = "chrome_read";
pub(in crate::session::ai::assistant) const CHROME_CLICK: &str = "chrome_click";
pub(in crate::session::ai::assistant) const CHROME_NAVIGATE: &str = "chrome_navigate";
pub(in crate::session::ai::assistant) const CHROME_TOOLS: [&str; 12] = [
    CHROME_TABS,
    CHROME_OPEN,
    CHROME_SNAPSHOT,
    CHROME_CLICK,
    CHROME_TYPE,
    CHROME_SELECT,
    CHROME_KEY,
    CHROME_WAIT,
    CHROME_READ,
    CHROME_NAVIGATE,
    CHROME_DOWNLOAD,
    CHROME_UPLOAD,
];
/// The most proposals to use a site waiting at once, over all chats.
const PROPOSALS_KEPT: usize = 64;

/// Whether `tool` is one of Chrome's.
pub(in crate::session::ai::assistant) fn is_chrome_tool(tool: &str) -> bool {
    CHROME_TOOLS.contains(&tool)
}

/// Chrome's tools, as the model is told them.
pub(in crate::session::ai::assistant) fn chrome_tools() -> Vec<AiTool> {
    let approve = "The first time this chat uses a site, the person approves it; then it is used without asking.";
    let tab = json!({"type": "integer", "minimum": 1, "description": "The tab's number (the tab used last when not said)"});
    let tool = |name: &str, description: String, schema: Value| AiTool { name: name.into(), description, schema };
    let mut tools = vec![
        tool(
            CHROME_TABS,
            "List the HTTPS tabs open in the person's Chrome: each one's number, its site, whether it's in front, and its title (only on sites approved in this chat).".into(),
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        ),
        tool(
            CHROME_OPEN,
            format!("Open an HTTPS page in a new background tab of the person's Chrome, waiting for it to load; gives its tab number. Each call adds a tab that stays open: to go on in a tab already open (chrome_tabs lists them), or to follow a link on its page, use chrome_navigate or chrome_click in that tab instead. {approve} Example: {{\"url\": \"https://example.org/\"}}."),
            json!({"type": "object", "properties": {"url": {"type": "string", "description": "The page's HTTPS address"}}, "required": ["url"], "additionalProperties": false}),
        ),
    ];
    tools.extend(page::tools(approve));
    tools.extend([
        tool(
            CHROME_READ,
            format!("Read a tab's title, address, or the text of the one visible element a CSS selector matches (the page's body when not said). {approve} Example: {{\"tab\": 12, \"what\": \"text\", \"selector\": \"main\"}}."),
            json!({"type": "object", "properties": {
                "tab": tab,
                "what": {"type": "string", "enum": ["title", "url", "text"]},
                "selector": {"type": "string", "maxLength": mailcraft_model::job::CHROME_SELECTOR_MOST}},
                "additionalProperties": false}),
        ),
        tool(
            CHROME_NAVIGATE,
            "Go to an HTTPS address in a tab that's already open, waiting for it to load: the way to move from page to page in one task, in place of opening new tabs. The tab's site and the one it goes to are each approved the first time this chat uses them. Example: {\"tab\": 12, \"url\": \"https://example.org/orders\"}.".into(),
            json!({"type": "object", "properties": {
                "tab": tab,
                "url": {"type": "string", "description": "The HTTPS address to go to"}},
                "required": ["url"], "additionalProperties": false}),
        ),
    ]);
    tools.extend(files::tools());
    tools
}

/// What a tool's card says it does.
fn action_of(tool: &str) -> Phrase {
    match tool {
        CHROME_TABS => phrase!("List the Chrome tabs"),
        CHROME_OPEN => phrase!("Open a Chrome tab"),
        CHROME_READ => phrase!("Read a Chrome tab"),
        CHROME_SNAPSHOT => phrase!("Look at a Chrome tab"),
        CHROME_CLICK => phrase!("Click in a Chrome tab"),
        CHROME_TYPE => phrase!("Type in a Chrome tab"),
        CHROME_SELECT => phrase!("Choose an option in a Chrome tab"),
        CHROME_KEY => phrase!("Press a key in a Chrome tab"),
        CHROME_WAIT => phrase!("Wait in a Chrome tab"),
        CHROME_DOWNLOAD => phrase!("Download a file in a Chrome tab"),
        CHROME_UPLOAD => phrase!("Upload a file in a Chrome tab"),
        _ => phrase!("Go to a page in a Chrome tab"),
    }
}

/// What a step of Chrome's tool `tool` does, as its card's line says it, without its sites: for
/// where only a step's tool is known (a reply's record, as the Agents board reads it). None for
/// a tool that isn't Chrome's.
pub fn chrome_step(tool: &str) -> Option<Phrase> {
    is_chrome_tool(tool).then(|| action_of(tool))
}

/// What a card asking for a file moved says: its file (an upload's) and site.
fn transfer_of(op: &ChromeOp) -> Option<Phrase> {
    match op {
        ChromeOp::Download { host, .. } => Some(phrase!("Download a file from {site} in Chrome", site = host.as_str())),
        ChromeOp::Upload { host, name, .. } => Some(phrase!("Upload {name} to {site} in Chrome", name = name.as_str(), site = host.as_str())),
        _ => None,
    }
}

/// What a tool's card says it did, on `sites`.
fn line_of(tool: &str, sites: &[String]) -> Phrase {
    if sites.is_empty() { action_of(tool) } else { phrase!("{call}: {args}", call = action_of(tool), args = sites.join(", ")) }
}

/// Chrome's calls waiting, queued behind another on the same connection, and what cards not
/// decided yet ask for, by chat and call.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct ChromeState {
    waits: BTreeMap<u64, Waiting>,
    proposed: HashMap<(String, String), Proposal>,
}

/// What a card asks for: `op`, on connection `binding`, its sites approved with it; and for a
/// form's submission Chrome asked about, the site the form sends to (approved too), the action
/// then going again with that one submission allowed.
struct Proposal {
    binding: u64,
    op: ChromeOp,
    form: Option<String>,
}

/// A call waiting: its chat and call, its line in the record, its connection, what it asks
/// Chrome, whether the person approved the form it submits, whether it was sent (one at a
/// time on a connection), and whether it was asked again after Chrome didn't answer in time
/// (once, and only what reads or waits: `came.rs`).
struct Waiting {
    chat: String,
    call: String,
    line: u64,
    binding: u64,
    op: ChromeOp,
    submit: bool,
    sent: bool,
    again: bool,
}

impl Session {
    /// Whether `chat` may hold Chrome's tools, connected or not: Chrome its browser, not a run
    /// arriving mail started, not a helper, under no skill that only reads and no plugin that
    /// keeps them from it.
    fn chrome_fits(&self, chat: &Chat) -> bool {
        let reads_only = self.reads_only(chat);
        !chat.started_by_mail
            && chat.helper.is_none()
            && !reads_only
            && self.prefs.ai.browser_for_chat(chat) == Some(BrowserTarget::ChromeTab)
            && self.plugin_chat_tool(chat, CHROME_READ)
    }

    /// Chrome's tools, for `chat`, when it holds a connection Chrome took.
    pub(in crate::session::ai::assistant) fn chrome_offered(&self, chat: &Chat) -> Vec<AiTool> {
        if self.chrome_link(&chat.id).is_some() && self.chrome_fits(chat) { chrome_tools() } else { Vec::new() }
    }

    /// What `chat`'s model is told of Chrome, given `tools`: how to use it when it has Chrome's
    /// tools; that it isn't connected when it would have them once it is; else nothing (a skill
    /// that can't use it, a run arriving mail started), so it never says Chrome is there to use.
    pub(in crate::session::ai::assistant) fn chrome_said(&self, chat: &Chat, tools: &[AiTool]) -> String {
        if tools.iter().any(|t| is_chrome_tool(&t.name)) {
            let scripts = if tools.iter().any(|t| t.name == script::RUN_SCRIPT) {
                " A kept script's browser() reaches the same Chrome, only on sites approved here, in the tab given as `tab`: read_title, read_url, read_text, snapshot, click (a selector, or a ref from snapshot), click_label, click_role, type, replace_label, replace_role, press_key, wait_for and navigate."
            } else {
                ""
            };
            return format!(
                "\nThe person connected their Chrome to this chat through the MailCraft extension. Use it with the chrome_ tools: chrome_tabs lists its HTTPS tabs by number, chrome_open opens a page in a new tab. In a tab, take chrome_snapshot first: its page map lists what can be acted on, each with a ref (e5). Then act by ref with chrome_click, chrome_type, chrome_select and chrome_key, and read what each says changed (the address, new tabs, items added with their refs), so a new map is rarely needed. After anything that loads, use chrome_wait. chrome_read reads a title, address or text, chrome_navigate goes to an address, chrome_download brings a file into this chat and chrome_upload puts one of its files into a page. The first time this chat uses a site, the person approves it on a card; AI settings say whether downloads, uploads and submitting forms (a submit button, Enter in a form) on approved sites run unasked, are asked each time, or are off, and a form sending to another site has that site approved first. Passwords, file fields and links that open elsewhere stay the person's, and they can take control of Chrome or disconnect it at any time.{scripts}"
            );
        }
        if self.chrome_fits(chat) && !self.ai.assistant.chrome_tabs.contains_key(&chat.id) {
            return "\nThe person chose Chrome as this chat's browser, but it isn't connected: when they want something done in Chrome, ask them to choose Connect in the MailCraft extension and allow it in this chat.".into();
        }
        String::new()
    }

    /// Why `chat` may not use Chrome now; none when it may.
    fn chrome_refused(&self, chat: &Chat) -> Option<String> {
        let ai = &self.prefs.ai;
        if chat.started_by_mail {
            return Some("Chrome isn't given to a run arriving mail started".into());
        }
        if !self.chrome_fits(chat) {
            return Some("Chrome isn't this chat's to use: its browser, skill or plugin keeps it from it".into());
        }
        if self.chrome_link(&chat.id).is_none() {
            return Some("Chrome isn't connected to this chat: the person connects it with the MailCraft extension".into());
        }
        if !chat.accounts.is_empty() && ai.local_only {
            return Some("this chat holds mail, and only models on this computer or its network may be asked: Chrome isn't used in it. The person can ask in a new chat".into());
        }
        if chat.accounts.iter().any(|a| ai.accounts.get(a) != Some(&AiReach::Any)) {
            return Some("this chat holds mail of an account whose mail may go only to local models: Chrome isn't used in it. The person can ask in a new chat".into());
        }
        None
    }

    /// What `call` asks Chrome, in `chat`'s connection: its tab's site as last seen.
    fn chrome_op_of(&self, chat: &Chat, call: &AiToolCall, file: Option<(String, String, Vec<u8>)>) -> Result<ChromeOp, String> {
        let link = self.chrome_link(&chat.id).ok_or("Chrome isn't connected to this chat")?;
        let text = |k: &str| call.input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        let url = || {
            let url = text("url");
            chrome_site(&url).map(|_| url).ok_or_else(|| "give `url`: an HTTPS address, with no name or password in it".to_string())
        };
        let tab_site = || -> Result<(u32, String), String> {
            let tab = match call.input.get("tab") {
                None | Some(Value::Null) => link.last_tab.ok_or("give `tab`: a tab's number, as chrome_tabs gives it")?,
                Some(v) => v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("`tab` is a tab's number, as chrome_tabs gives it")?,
            };
            let site = link
                .tabs
                .get(&tab)
                .cloned()
                .ok_or_else(|| format!("MailCraft doesn't know which site tab {tab} is on: list the tabs with chrome_tabs first"))?;
            Ok((tab, site))
        };
        let op = match call.name.as_str() {
            CHROME_TABS => ChromeOp::ListTabs {},
            CHROME_OPEN => ChromeOp::OpenTab { url: url()? },
            CHROME_READ => {
                let (tab, host) = tab_site()?;
                match text("what").as_str() {
                    "title" => ChromeOp::ReadTitle { tab, host },
                    "url" => ChromeOp::ReadUrl { tab, host },
                    "" | "text" => {
                        let selector = Some(text("selector")).filter(|s| !s.is_empty()).unwrap_or_else(|| "body".into());
                        ChromeOp::ReadText { tab, host, selector }
                    }
                    _ => return Err("`what` is title, url or text".into()),
                }
            }
            CHROME_SNAPSHOT | CHROME_CLICK | CHROME_TYPE | CHROME_SELECT | CHROME_KEY | CHROME_WAIT => {
                let (tab, host) = tab_site()?;
                page::op_of(call, tab, host).unwrap_or_else(|| Err("not a page map's tool".into()))?
            }
            CHROME_DOWNLOAD => {
                let (tab, host) = tab_site()?;
                let selector = Some(text("selector")).filter(|s| !s.is_empty());
                let url = Some(text("url")).filter(|u| !u.is_empty());
                if url.as_deref().is_some_and(|u| chrome_site(u).as_ref() != Some(&host)) {
                    return Err(format!("`url` must be an HTTPS address on {host}, the tab's site: or give the link's `selector`"));
                }
                ChromeOp::Download { tab, host, selector, url }
            }
            CHROME_UPLOAD => {
                let (tab, host) = tab_site()?;
                let (name, mime, data) = file.ok_or("give the file to upload")?;
                let name = name.trim().to_string();
                let drop = call.input.get("drop").and_then(Value::as_bool).unwrap_or(false);
                let data = mailcraft_model::base64::encode(&data);
                ChromeOp::Upload { tab, host, selector: text("selector"), name, mime, data, drop }
            }
            _ => {
                let (tab, host) = tab_site()?;
                ChromeOp::Navigate { tab, host, url: url()? }
            }
        };
        op.checked().map_err(str::to_string)
    }

    /// A call to one of Chrome's tools in `chat`: sent, the call waiting for Chrome, when every
    /// site it reaches is approved; else proposed, for the person to approve its sites; or why
    /// it can't be made.
    pub(in crate::session::ai::assistant) fn tool_chrome(&mut self, chat: &Chat, call: &AiToolCall) -> Outcome {
        let action = action_of(&call.name);
        if let Some(why) = self.chrome_refused(chat) {
            return Outcome::failed(&action, why);
        }
        let file = if call.name == CHROME_UPLOAD {
            match self.chrome_upload_file(chat, call) {
                Ok(file) => Some(file),
                Err(why) => return Outcome::failed(&action, why),
            }
        } else {
            None
        };
        let op = match self.chrome_op_of(chat, call, file) {
            Ok(op) => op,
            Err(why) => return Outcome::failed(&action, why),
        };
        let sites = op.sites();
        if let Some(site) = sites.iter().find(|s| ScriptHttp::host_blocked(s, &self.prefs.ai.script_blocked_hosts)) {
            return Outcome::failed(&action, format!("{site} is blocked in AI settings"));
        }
        if let Some(why) = self.chrome_files_off(&op) {
            return Outcome::failed(&action, why);
        }
        let Some(link) = self.chrome_link(&chat.id) else { return Outcome::failed(&action, "Chrome isn't connected to this chat".into()) };
        let binding = link.binding;
        let asked: Vec<String> = sites.iter().filter(|s| !link.approved(s)).cloned().collect();
        let each_time = self.chrome_files_mode(&op) == Some(crate::ChromeFiles::Ask);
        if asked.is_empty() && !each_time {
            self.chrome_send(&chat.id, &call.id, binding, op, false);
            return Outcome::Scripting { what: line_of(&call.name, &sites) };
        }
        if let ChromeOp::Upload { data, .. } = &op {
            let waiting: usize =
                self.ai.assistant.chrome.proposed.values().map(|p| if let ChromeOp::Upload { data, .. } = &p.op { data.len() } else { 0 }).sum();
            if waiting.saturating_add(data.len()) > UPLOADS_WAITING_MOST {
                return Outcome::failed(&action, "too many uploads wait for the person's approval: ask again once they've answered".into());
            }
        }
        let what = transfer_of(&op).unwrap_or(action);
        self.chrome_propose(&chat.id, &call.id, Proposal { binding, op, form: None });
        if asked.is_empty() {
            return Outcome::Proposed { what, messages: Vec::new() };
        }
        let allow = phrase!("Let MailCraft's AI use {sites} in Chrome", sites = asked.join(", "));
        Outcome::Proposed { what: phrase!("{call}: {args}", call = allow, args = what), messages: Vec::new() }
    }

    /// What chat `chat`'s call `call` asks, kept for its card: the oldest card's let go past
    /// [`PROPOSALS_KEPT`].
    fn chrome_propose(&mut self, chat: &str, call: &str, proposal: Proposal) {
        let proposed = &mut self.ai.assistant.chrome.proposed;
        if proposed.len() >= PROPOSALS_KEPT
            && let Some(oldest) = proposed.keys().next().cloned()
        {
            proposed.remove(&oldest);
        }
        proposed.insert((chat.to_string(), call.to_string()), proposal);
    }

    /// The person approved `call`, one of Chrome's in `chat`: the sites its card named are
    /// approved for the connection (a form's too), and it's sent, waiting for Chrome; or why it
    /// can't be.
    pub(in crate::session::ai::assistant) fn chrome_approve(&mut self, chat: &Chat, call: &AiToolCall) -> (RunState, String) {
        let Some(Proposal { binding, op, form }) = self.ai.assistant.chrome.proposed.remove(&(chat.id.clone(), call.id.clone())) else {
            return (RunState::Failed, "Chrome reconnected or moved since this was asked: nothing was done. Ask again.".into());
        };
        let forms_off = form.is_some() && self.prefs.ai.chrome_forms == crate::ChromeFiles::Off;
        if let Some(why) = self.chrome_refused(chat).or_else(|| self.chrome_files_off(&op)).or_else(|| forms_off.then(|| forms::FORMS_OFF.into())) {
            return (RunState::Failed, why);
        }
        if let Some(site) = form.as_ref().filter(|s| ScriptHttp::host_blocked(s, &self.prefs.ai.script_blocked_hosts)) {
            return (RunState::Failed, format!("the form sends to {site}, which is blocked in AI settings: nothing was submitted"));
        }
        let Some(link) = self.chrome_link_mut(&chat.id).filter(|l| l.binding == binding) else {
            return (RunState::Failed, "Chrome reconnected or moved since this was asked: nothing was done. Ask again.".into());
        };
        for site in op.sites().into_iter().chain(form.clone()) {
            if !link.approved(&site) {
                link.sites.push(site);
            }
        }
        self.chrome_send(&chat.id, &call.id, binding, op, form.is_some());
        (RunState::Waiting, String::new())
    }

    /// Whether `call`, one of Chrome's proposed in chat `chat`, asks to submit a form (else it
    /// asks for a site's first use).
    pub(in crate::session::ai::assistant) fn chrome_asks_form(&self, chat: &str, call: &str) -> bool {
        self.ai.assistant.chrome.proposed.get(&(chat.to_string(), call.to_string())).is_some_and(|p| p.form.is_some())
    }

    /// The person declined `call`, one of Chrome's in chat `chat`: what it asked is forgotten.
    pub(in crate::session::ai::assistant) fn chrome_declined(&mut self, chat: &str, call: &str) {
        self.ai.assistant.chrome.proposed.remove(&(chat.to_string(), call.to_string()));
    }
}
