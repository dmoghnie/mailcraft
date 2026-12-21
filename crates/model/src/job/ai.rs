//! Asking a language model, for MailCraft's own AI: which server and model, what is asked, and
//! what came back. The engine words the question; `net` sends it.

mod browser;
mod chrome;
mod pictures;
mod web;
/// Maximum number of concurrent private browser workers across all chats.
pub const BROWSER_RUNS_MOST: usize = 4;

pub use browser::{BrowserAction, BrowserPaneAction, BrowserResult, browser_key_code};
pub use chrome::{
    CHROME_DOWNLOAD_MOST, CHROME_FIND_TEXT_MOST, CHROME_FORM_SITES_MOST, CHROME_KEYS, CHROME_MAP_ITEMS_MOST, CHROME_SELECTOR_MOST, CHROME_TYPE_MOST,
    CHROME_UPLOAD_MOST, CHROME_WAIT_MOST_MS, ChromeFormPolicy, ChromeMapMode, ChromeOp, ChromeSubmit, ChromeTarget, ChromeWait, chrome_file_name_ok,
    chrome_mime_ok, chrome_ref_ok, chrome_site,
};
pub use pictures::{AiPages, PICTURE_DECODE_MOST, PICTURE_FILE_MOST, PICTURE_SIDE_MOST, PICTURES_MOST};
pub use web::{
    WEB_HIT_CHARS, WEB_HITS_MOST, WEB_LINK_CHARS, WEB_LINKS_MOST, WEB_PAGE_BYTES, WEB_PAGE_CHARS, WEB_QUERY_CHARS, WebFetch, WebHit, WebPage,
    WebPageKind, WebProvider, WebSearch,
};

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Secret;

/// The wire format a model's server speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiApi {
    /// OpenAI's Chat Completions, which most servers speak: OpenAI, xAI, Mistral, OpenRouter,
    /// Groq, DeepSeek, Google Gemini's compatible address, and the ones on a computer of the
    /// person's own (Ollama, LM Studio, llama.cpp's server).
    #[default]
    OpenAi,
    /// Anthropic's Messages.
    Anthropic,
    /// Ollama's own (`/api/chat`): told how much the model takes in, which its
    /// OpenAI-compatible address can't be (there, a longer prompt can lose its start without a
    /// word).
    Ollama,
}

/// How much a model that thinks before it answers is asked to: each server is told in its own
/// words (OpenAI's `reasoning_effort`, Anthropic's effort, Ollama's `think`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiEffort {
    /// Not at all, where the model can answer without.
    Off,
    Low,
    Medium,
    High,
    /// Above high, below the most: for long work of many steps, where a model has it.
    #[serde(rename = "xhigh")]
    XHigh,
    /// The most it can.
    Max,
}

impl AiEffort {
    /// Every one, least first.
    pub const ALL: [AiEffort; 6] = [AiEffort::Off, AiEffort::Low, AiEffort::Medium, AiEffort::High, AiEffort::XHigh, AiEffort::Max];

    /// Its name in the settings and the commands: `off`, `low`, `medium`, `high`, `xhigh`,
    /// `max`, as the servers name them.
    pub fn code(self) -> &'static str {
        match self {
            AiEffort::Off => "off",
            AiEffort::Low => "low",
            AiEffort::Medium => "medium",
            AiEffort::High => "high",
            AiEffort::XHigh => "xhigh",
            AiEffort::Max => "max",
        }
    }

    /// The level for a server that goes no higher than high (Ollama's `think`, an older model).
    pub fn at_most_high(self) -> AiEffort {
        match self {
            AiEffort::XHigh | AiEffort::Max => AiEffort::High,
            e => e,
        }
    }

    pub fn from_code(code: &str) -> Option<AiEffort> {
        AiEffort::ALL.into_iter().find(|e| e.code() == code)
    }
}

/// A model on a server: what a profile names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiEndpoint {
    pub api: AiApi,
    /// The server's API address, up to its version: `https://api.openai.com/v1`,
    /// `http://localhost:11434/v1`; Ollama's own, the server's: `http://localhost:11434`.
    pub url: String,
    pub model: String,
}

/// Who said a turn of a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiRole {
    User,
    Assistant,
}

/// A picture sent with a turn, to a model that sees them: its type (`image/png`) and its bytes
/// in base64; or a PDF ([`AI_PDF`]), sent as pictures of its pages: those `pages` says, else its
/// first few. It holds mail: its `Debug` form gives only its type and size.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiImage {
    pub media_type: String,
    pub base64: String,
    /// A PDF's pages to draw ([`PICTURES_MOST`] at most in all): none, its first few.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<AiPages>,
}

impl AiImage {
    /// Picture `data` of type `media_type` (or a PDF, [`AI_PDF`], its first few pages).
    pub fn new(media_type: &str, data: &[u8]) -> AiImage {
        AiImage { media_type: media_type.into(), base64: crate::encoding::base64::encode(data), pages: None }
    }

    /// PDF `data`'s pages `pages`, as pictures.
    pub fn pdf(data: &[u8], pages: AiPages) -> AiImage {
        AiImage { pages: Some(pages), ..AiImage::new(AI_PDF, data) }
    }
}

/// The type of an [`AiImage`] that's a PDF: a scan has no text to read, so `net` draws its first
/// pages as pictures as the question is sent.
pub const AI_PDF: &str = "application/pdf";

impl fmt::Debug for AiImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AiImage({}, <{} bytes>)", self.media_type, self.base64.len())
    }
}

/// One turn of a conversation with a model: what was said, the pictures with it (a user's), the
/// tools the model called in it (an assistant's), and what they gave back (a user's, answering
/// the turn before). Its `Debug` form gives only its size: it holds mail.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTurn {
    pub role: AiRole,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<AiToolCall>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<AiToolResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AiImage>,
    /// What the model thought in it, as its server gave it, to be sent back unchanged (an
    /// assistant's, from a server that asks for that: Anthropic's).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thoughts: Vec<AiThought>,
}

impl AiTurn {
    pub fn user(text: &str) -> AiTurn {
        AiTurn { role: AiRole::User, text: text.into(), calls: Vec::new(), results: Vec::new(), images: Vec::new(), thoughts: Vec::new() }
    }

    pub fn assistant(text: &str) -> AiTurn {
        AiTurn { role: AiRole::Assistant, text: text.into(), calls: Vec::new(), results: Vec::new(), images: Vec::new(), thoughts: Vec::new() }
    }

    /// Its bytes, as the record counts them.
    pub fn size(&self) -> usize {
        let calls = self.calls.iter().map(AiToolCall::size).sum::<usize>();
        let results = self.results.iter().map(|r| r.content.len()).sum::<usize>();
        let images = self.images.iter().map(|i| i.base64.len()).sum::<usize>();
        let thoughts = self.thoughts.iter().map(AiThought::size).sum::<usize>();
        self.text.len().saturating_add(calls).saturating_add(results).saturating_add(images).saturating_add(thoughts)
    }
}

/// A block of a model's thinking as its server gave it (Anthropic's `thinking`, signed, or
/// `redacted_thinking`), kept with the turn to be sent back unchanged: a model that thinks
/// between its tool calls goes on from it, and the server checks it wasn't changed. Its `Debug`
/// form gives only its size: what a model thinks holds mail.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiThought {
    /// Its place among the blocks of the answer it came in.
    #[serde(default)]
    pub at: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thinking: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature: String,
    /// A redacted block's data, its thinking then empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub redacted: String,
}

impl AiThought {
    pub fn size(&self) -> usize {
        self.thinking.len().saturating_add(self.signature.len()).saturating_add(self.redacted.len())
    }
}

impl fmt::Debug for AiThought {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AiThought({}, <{} bytes>)", self.at, self.size())
    }
}

impl fmt::Debug for AiTurn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AiTurn({:?}, <{} bytes>, {} calls, {} results)", self.role, self.size(), self.calls.len(), self.results.len())
    }
}

/// A tool a model may call: its name, what it does, and the JSON Schema of what it takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiTool {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// A model's call of a tool: the id its result answers, the tool, and what it was given (a JSON
/// object; a model's arguments that weren't JSON come as the text it sent). Its `Debug` form
/// gives only its size: what a model passes holds mail.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
}

impl AiToolCall {
    pub fn size(&self) -> usize {
        self.name.len().saturating_add(self.input.to_string().len())
    }
}

impl fmt::Debug for AiToolCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AiToolCall({}, <{} bytes>)", self.name, self.size())
    }
}

/// What a tool gave back, for the call `id`: its text, and whether it failed. Its `Debug` form
/// gives only its size.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiToolResult {
    pub id: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub error: bool,
}

impl fmt::Debug for AiToolResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AiToolResult(<{} bytes>, error {})", self.content.len(), self.error)
    }
}

/// What a model is asked: its instructions, the conversation so far, how long an answer may be,
/// and the tools it may call. Its `Debug` form gives only its size: it holds mail.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiChat {
    pub system: String,
    pub turns: Vec<AiTurn>,
    /// The longest answer, in tokens.
    pub max_tokens: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<AiTool>,
    /// What the model takes in at once, in tokens, for a server that's told (Ollama's own
    /// format); 0: the server's own.
    #[serde(default)]
    pub context: u32,
    /// Its temperature, in hundredths (0 to 200); none: the model's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<u16>,
    /// How much it thinks before it answers; none: as the model does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<AiEffort>,
    /// The JSON Schema its answer keeps to, as each server's structured output takes one (every
    /// object closed and each of its properties required, nothing recursive); none: free text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_schema: Option<Value>,
}

impl AiChat {
    /// One question, with its instructions.
    pub fn ask(system: &str, question: &str, max_tokens: u32) -> AiChat {
        AiChat { system: system.into(), turns: vec![AiTurn::user(question)], max_tokens, ..AiChat::default() }
    }

    /// Its bytes, as the record counts them: the instructions and every turn.
    pub fn size(&self) -> usize {
        self.system.len().saturating_add(self.turns.iter().map(AiTurn::size).sum::<usize>())
    }
}

impl fmt::Debug for AiChat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AiChat(<{} turns, {} bytes>, max_tokens {}, {} tools)", self.turns.len(), self.size(), self.max_tokens, self.tools.len())
    }
}

/// A model's answer: what it said, and the tools it called. Its `Debug` form gives only its size.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAnswer {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<AiToolCall>,
    /// What it thought before it answered, when the server sends it apart (a model that
    /// reasons: Qwen, DeepSeek, gpt-oss through Ollama).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thinking: String,
    /// Cut off at the chat's `max_tokens`.
    pub cut: bool,
    /// Bytes sent and received, for the record of what went where.
    pub sent: u64,
    pub received: u64,
    /// Tokens read and written, as the server counted them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    /// Of `input_tokens`, those the server read from its cache of a question that began the
    /// same, and those it wrote to that cache, where it said: priced apart from the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<u64>,
    /// Its thinking as the server gave it, to go back with the turn ([`AiTurn::thoughts`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thoughts: Vec<AiThought>,
    /// How long the question took, from sending it to its answer's end, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub millis: Option<u64>,
}

impl fmt::Debug for AiAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "AiAnswer(<{} bytes>, {} calls, <{} bytes thought>, cut {}, sent {}, received {})",
            self.text.len(),
            self.calls.len(),
            self.thinking.len(),
            self.cut,
            self.sent,
            self.received
        )
    }
}

/// A script's HTTP exchange. URLs, headers and bodies can hold credentials.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptHttp {
    pub url: String,
    pub method: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
    pub timeout_ms: u64,
}

/// Every navigation and proxied connection must pass the global denylist and the optional
/// exact destinations approved for the plugin that owns this run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserNetworkPolicy {
    pub blocked: Vec<String>,
    pub allowed: Option<Vec<String>>,
}

impl BrowserNetworkPolicy {
    pub fn denies(&self, host: &str) -> bool {
        ScriptHttp::host_blocked(host, &self.blocked)
            || self.allowed.as_ref().is_some_and(|allow| !allow.iter().any(|s| s.eq_ignore_ascii_case(host)))
    }
}

impl From<Vec<String>> for BrowserNetworkPolicy {
    fn from(blocked: Vec<String>) -> Self {
        Self { blocked, allowed: None }
    }
}

impl ScriptHttp {
    /// Extract only the host for destination checks and metadata-only audit records.
    pub fn https_host(url: &str) -> Option<&str> {
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        let authority = rest.split(['/', '?', '#']).next()?;
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (host, port) = v6.split_once(']')?;
            host.parse::<std::net::Ipv6Addr>().ok()?;
            (host, port)
        } else {
            let end = authority.find(':').unwrap_or(authority.len());
            let (host, port) = authority.split_at(end);
            if host.is_empty() || host.len() > 253 || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
                return None;
            }
            (host, port)
        };
        if !port.is_empty() && port.strip_prefix(':')?.parse::<u16>().ok()? == 0 {
            return None;
        }
        Some(host)
    }

    /// A domain entry covers the domain and every subdomain.
    pub fn host_blocked(host: &str, blocked: &[String]) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            return blocked.iter().any(|entry| entry.parse::<std::net::IpAddr>().is_ok_and(|other| other.to_canonical() == ip.to_canonical()));
        }
        blocked.iter().any(|entry| host == *entry || host.strip_suffix(entry.as_str()).is_some_and(|prefix| prefix.ends_with('.')))
    }
}

impl fmt::Debug for ScriptHttp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptHttp").field("body_bytes", &self.body.len()).finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptHttpResponse {
    pub status: u16,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
}

impl fmt::Debug for ScriptHttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptHttpResponse").field("status", &self.status).field("body_bytes", &self.body.len()).finish_non_exhaustive()
    }
}

/// A script run chooses a bundled browser or an explicitly configured loopback debugger.
/// Existing configuration and queued jobs store the latter as an address string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum BrowserTarget {
    Cef,
    AgentBrowser,
    /// The Chrome tab explicitly paired to this chat in the desktop UI.
    ChromeTab,
    Endpoint(std::net::SocketAddr),
    /// A configured MCP server selected for its tools. It does not own a native pane.
    Mcp(String),
}

impl std::str::FromStr for BrowserTarget {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if let Some(name) = value.strip_prefix("mcp:") {
            if name.len() <= 40
                && name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
            {
                return Ok(Self::Mcp(name.to_owned()));
            }
            return Err("give the configured MCP server name after mcp:");
        }
        if value == "agent-browser" {
            return Ok(Self::AgentBrowser);
        }
        if value == "chrome-tab" {
            return Ok(Self::ChromeTab);
        }
        if value == "cef" {
            return Ok(Self::Cef);
        }
        value
            .parse::<std::net::SocketAddr>()
            .ok()
            .filter(|address| address.ip().is_loopback() && address.port() != 0)
            .map(Self::Endpoint)
            .ok_or("choose cef or a loopback address with a nonzero port")
    }
}
impl TryFrom<String> for BrowserTarget {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}
impl From<BrowserTarget> for String {
    fn from(target: BrowserTarget) -> Self {
        target.to_string()
    }
}
impl fmt::Display for BrowserTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cef => f.write_str("cef"),
            Self::AgentBrowser => f.write_str("agent-browser"),
            Self::ChromeTab => f.write_str("chrome-tab"),
            Self::Endpoint(address) => address.fmt(f),
            Self::Mcp(name) => write!(f, "mcp:{name}"),
        }
    }
}

/// Whether a local browser can be used, as a check found it without starting one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowserReadiness {
    Ready,
    /// The program isn't where MailCraft looks for it: agent-browser not installed, or CEF not
    /// part of this installation.
    NotInstalled,
    /// Nothing answers at the debugging endpoint.
    NotAnswering,
    /// Something answers at the endpoint, but not as a browser's debugging endpoint.
    NotABrowser,
}

/// How long the network layer gives a check of the local browsers ([`AiWork::CheckBrowsers`]):
/// what hasn't answered by then is said not to, so a service that answers a byte at a time
/// can't keep the check going.
pub const BROWSER_CHECK_SECONDS: u64 = 10;

/// Work for the network layer's models.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "work", rename_all = "camelCase")]
pub enum AiWork {
    /// The person allowed Chrome's request `request` ([`AiDone::ChromeAsked`]) in a chat: the
    /// connection is `binding` from now on, and Chrome's extension names the chat `chat`.
    ChromeAccept {
        request: u64,
        binding: u64,
        chat: String,
    },
    /// The person denied Chrome's request `request`: the extension is told so.
    ChromeRefuse {
        request: u64,
    },
    /// The connection moved to another chat: the extension names it `chat` from now on.
    ChromeLabel {
        binding: u64,
        chat: String,
    },
    ChromeDisconnect {
        binding: u64,
    },
    ChromeAction {
        id: u64,
        binding: u64,
        op: ChromeOp,
        blocked: Vec<String>,
        /// A kept script's own sites, when its permissions name them.
        allowed: Option<Vec<String>>,
        /// Whether a form may be submitted, and to which sites (`chrome/forms.rs`).
        #[serde(default)]
        forms: ChromeFormPolicy,
        remaining_ms: u64,
    },
    Browser {
        id: u64,
        run: u64,
        endpoint: BrowserTarget,
        blocked: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allowed: Option<Vec<String>>,
        /// A chat-scoped page stays with its owner until that chat releases the worker.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_open: bool,
        action: BrowserAction,
        remaining_ms: u64,
    },
    CloseBrowser {
        run: u64,
    },
    /// See whether each of `targets` could be used, starting no browser: a program looked for,
    /// an endpoint asked for its version. Answered by [`AiDone::BrowsersChecked`].
    CheckBrowsers {
        id: u64,
        targets: Vec<BrowserTarget>,
    },
    ScriptHttp {
        id: u64,
        request: ScriptHttp,
        hosts: Vec<String>,
    },
    /// Search the web through `search`'s provider, with the key kept for it
    /// ([`WebProvider::key_name`]); answered by [`AiDone::WebSearched`] with the same `id`.
    WebSearch {
        id: u64,
        search: WebSearch,
    },
    /// Fetch a page from the public internet by its link, over HTTPS; answered by
    /// [`AiDone::WebFetched`] with the same `id`.
    WebFetch {
        id: u64,
        fetch: WebFetch,
    },
    /// Ask a model, with the key kept in the keychain under `key` (none: a server that takes
    /// none); answered by [`AiDone::Answered`] with the same `id`. Streamed, the answer comes as
    /// it's written too, in [`AiDone::Part`]s before it.
    Ask {
        id: u64,
        endpoint: AiEndpoint,
        key: Option<String>,
        chat: AiChat,
        #[serde(default)]
        stream: bool,
    },
    /// Keep a key in the keychain under `name`, or forget it (`None`); answered by
    /// [`AiDone::KeySaved`].
    SaveKey {
        name: String,
        key: Option<Secret>,
    },
    /// Stop asking question `id`: its connection shut and its place given back at once, the
    /// model answering no more. It's answered as it ends, with an error.
    Cancel {
        id: u64,
    },
    /// Embed `texts` with the model, for search by meaning, its key as [`AiWork::Ask`]'s;
    /// answered by [`AiDone::Embedded`] with the same `id`.
    Embed {
        id: u64,
        endpoint: AiEndpoint,
        key: Option<String>,
        texts: Vec<String>,
    },
    /// Ask `endpoint`'s server how much its model takes in at once (fork issue 146), for
    /// profile `profile`, with its key as [`AiWork::Ask`]'s; answered by [`AiDone::Limits`].
    Limits {
        profile: String,
        endpoint: AiEndpoint,
        key: Option<String>,
    },
    /// Bring search by meaning's vectors for `account` up to its mail: each message without one
    /// embedded by `endpoint`'s model (`model` names it, as the vectors keep it), a few at a
    /// time, newest first, and those of mail gone let go. Reported by [`AiDone::Meaning`] with
    /// the same `id` as it goes; stopped by [`AiWork::Cancel`].
    Meaning {
        id: u64,
        account: String,
        endpoint: AiEndpoint,
        key: Option<String>,
        model: String,
    },
    /// The messages likest `vector` in each of `accounts`' vectors made by `model` (as
    /// [`AiWork::Meaning`] names it), likest first: at most `most` an account, each at least
    /// `least` alike ([`crate::search::meaning::likeness`]). Answered by
    /// [`AiDone::MeaningNearest`] with the same `id`, with how many vectors `model` made each
    /// account has; `most` 0 asks for those counts alone. Stopped by [`AiWork::Cancel`].
    MeaningNearest {
        id: u64,
        model: String,
        vector: Vec<i8>,
        most: u32,
        least: i32,
        accounts: Vec<NearestIn>,
    },
}

/// An account whose vectors [`AiWork::MeaningNearest`] searches, and the messages searched.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NearestIn {
    pub account: String,
    /// The identities of the messages searched (`mailcraft_store::search::meaning_identity`),
    /// at most [`crate::search::meaning::AMONG_MOST`]; none: all the account's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub among: Option<Vec<u64>>,
}

/// What a model's server says of how much the model takes in at once, in tokens: what's not
/// said, none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModelLimits {
    /// What the model was made to take in (Ollama's `<arch>.context_length`, llama.cpp's
    /// `n_ctx_train`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trained: Option<u32>,
    /// What its server is set to: Ollama's model's own `num_ctx` (a request may ask for
    /// another), llama.cpp's `n_ctx` (set when it started).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<u32>,
    /// The server's setting holds for every request: none takes in more.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
}

/// What the network layer's models did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "done", rename_all = "camelCase")]
pub enum AiDone {
    /// Chrome's extension asks to connect (its Connect chosen): request `request`, from the
    /// Chrome profile the extension names `profile`. A newer request ends any before it.
    ChromeAsked {
        request: u64,
        profile: String,
    },
    /// Chrome's request `request` ended unanswered: withdrawn in Chrome, replaced by a newer
    /// one, or not answered in time.
    ChromeAskEnded {
        request: u64,
    },
    /// The connection allowed in a chat began (`connected`), or it ended or never began.
    ChromeConnection {
        binding: u64,
        connected: bool,
    },
    /// The provider explicitly identified a context limit on this request.
    ContextRejected {
        id: u64,
    },
    /// Only a trusted browser worker can request human input for its active action.
    BrowserHandoff {
        id: u64,
    },
    Browser {
        id: u64,
        result: BrowserResult,
    },
    ScriptHttp {
        id: u64,
        result: Result<ScriptHttpResponse, String>,
    },
    /// What [`AiWork::WebSearch`] `id` found, or why nothing (never with the key).
    WebSearched {
        id: u64,
        result: Result<Vec<WebHit>, String>,
    },
    /// The page [`AiWork::WebFetch`] `id` read, or why not.
    WebFetched {
        id: u64,
        result: Result<WebPage, String>,
    },
    /// What [`AiWork::CheckBrowsers`] `id` found, a target at a time.
    BrowsersChecked {
        id: u64,
        states: Vec<(BrowserTarget, BrowserReadiness)>,
    },
    /// The answer to [`AiWork::Ask`] `id`, or why there's none.
    Answered {
        id: u64,
        answer: Option<AiAnswer>,
        error: Option<String>,
    },
    /// What more of a streamed answer `id` came: its text and its thinking since the last part.
    Part {
        id: u64,
        text: String,
        thinking: String,
    },
    /// What [`AiWork::Limits`] found for `profile` as it was at `endpoint`, or why nothing.
    Limits {
        profile: String,
        endpoint: AiEndpoint,
        limits: Option<ModelLimits>,
        error: Option<String>,
    },
    /// A key kept or forgotten, or why it couldn't be.
    KeySaved {
        name: String,
        error: Option<String>,
    },
    /// The vectors [`AiWork::Embed`] `id` asked for, one a text in their order, each kept as
    /// [`crate::search::meaning::quantized`] keeps it; or why there are none.
    Embedded {
        id: u64,
        vectors: Vec<Vec<i8>>,
        error: Option<String>,
    },
    /// How far [`AiWork::Meaning`] `id` got: of `account`'s `total` messages, `embedded` have a
    /// vector; `sent`, the bytes of text sent to the model since it last said. `finished` once
    /// it ends, with why when it failed.
    Meaning {
        id: u64,
        account: String,
        embedded: u64,
        total: u64,
        sent: u64,
        finished: bool,
        error: Option<String>,
    },
    /// What [`AiWork::MeaningNearest`] `id` found: each account's likest messages, by identity
    /// with how alike, likest first; and how many vectors the model made each account has. With
    /// why, when it couldn't search them all: an account whose vectors couldn't be read has no
    /// count, and the others are still searched; once stopped, what was found before is kept.
    MeaningNearest {
        id: u64,
        hits: Vec<(String, Vec<(u64, i32)>)>,
        counts: Vec<(String, u64)>,
        error: Option<String>,
    },
}
