//! MCP servers the person adds, as the network layer reaches them (a program MailCraft starts,
//! or a server on the web), the tools they list, and the work asked of them: tools listed, a
//! tool called, a sign-in to a server on the web, a connection closed. While a tool runs, a
//! server may ask something of MailCraft in turn, as far as the person lets it ([`McpLets`]):
//! a model's answer (sampling) or the person's (elicitation), checked and capped by the
//! network layer ([`McpAsk`]) and answered by the engine ([`McpAnswer`]).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

/// Where an MCP server is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpTarget {
    /// A program MailCraft starts, with what it's given; its key, when it has one, goes in the
    /// environment variable `key_env`.
    #[serde(rename_all = "camelCase")]
    Program {
        command: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_env: Option<String>,
    },
    /// A server on the web, by its address; its key goes as a bearer token, or, once signed in
    /// to it (`oauth`), a token its authorization server gave.
    Web {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        oauth: Option<McpOAuth>,
    },
}

/// How MailCraft signs in to a server on the web that asks for it (MCP's authorization): the
/// app registered with the server's authorization server, which gives tokens good for that
/// server alone. The tokens themselves are in the keychain, never here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct McpOAuth {
    /// The authorization server's name, as its metadata gave it.
    pub issuer: String,
    pub token_url: String,
    pub client_id: String,
    /// The server's address the tokens are for (RFC 8707).
    pub resource: String,
    /// What was asked for; empty when the server named nothing.
    pub scope: String,
}

impl Default for McpTarget {
    fn default() -> Self {
        McpTarget::Web { url: String::new(), oauth: None }
    }
}

/// A tool an MCP server listed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct McpTool {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// What the server says it does.
    pub about: String,
    /// What it takes: a JSON Schema object.
    pub schema: Value,
    /// The server says it changes nothing (`readOnlyHint`): called without asking the person.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

/// Work for the network layer's MCP servers. `key`: the name the server's key is kept under
/// in the keychain, none when it has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "work", rename_all = "camelCase")]
pub enum McpWork {
    /// List server `server`'s tools; answered by [`McpDone::Listed`]. `lets`: what the
    /// connection, made for it when there's none, tells the server it may ask.
    List {
        server: String,
        target: McpTarget,
        key: Option<String>,
        #[serde(default)]
        lets: McpLets,
    },
    /// Call `tool` of server `server` with `args`; answered by [`McpDone::Called`], the same `id`,
    /// after any [`McpDone::Asked`] of the server's while it runs.
    Call {
        id: u64,
        server: String,
        target: McpTarget,
        key: Option<String>,
        tool: String,
        args: Value,
        #[serde(default)]
        lets: McpLets,
    },
    /// The answer to what a server asked ([`McpDone::Asked`]'s `ask`), for the call waiting on it.
    Answer { ask: u64, answer: McpAnswer },
    /// Sign in to server `server` at `url` in the browser, its tokens kept under `key`;
    /// answered by [`McpDone::SignedIn`].
    SignIn { server: String, url: String, key: String },
    /// Close the connection to server `server` (turned off, changed or removed): its program ends.
    Close { server: String },
}

/// What the network layer's MCP servers did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "done", rename_all = "camelCase")]
pub enum McpDone {
    /// Server `server`'s tools, or why they couldn't be listed.
    Listed { server: String, tools: Vec<McpTool>, error: Option<String> },
    /// What call `id` gave, or why it failed.
    Called { id: u64, result: Option<Value>, error: Option<String> },
    /// Signed in to server `server`: how, from now on; or why not.
    SignedIn { server: String, oauth: Option<McpOAuth>, error: Option<String> },
    /// Server `server`, running call `id`, asks `question`: the call waits for
    /// [`McpWork::Answer`] with the same `ask`, or answers itself once it has waited too long.
    Asked { id: u64, server: String, ask: u64, question: McpAsk },
}

/// What a server is let ask of MailCraft while its tools run: told to it as the connection is
/// made (MCP's client capabilities), so one let nothing is told of neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct McpLets {
    /// To have a model answer it (`sampling/createMessage`).
    pub sampling: bool,
    /// To ask the person to fill in a form (`elicitation/create`).
    pub ask_person: bool,
}

/// What a server asked of MailCraft while a tool ran, as the network layer checked and capped
/// it. It may hold mail a tool was given: its `Debug` form gives only its sizes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpAsk {
    /// A model's answer to `turns`, after `system` (the server's instructions, maybe empty), at
    /// most `max_tokens` long.
    #[serde(rename_all = "camelCase")]
    Sample { system: String, turns: Vec<McpTurn>, max_tokens: u32 },
    /// The person's answer to `message`, as `fields` ask it.
    Elicit { message: String, fields: Vec<McpField> },
}

impl McpAsk {
    /// Its bytes of text, as the record counts what's sent.
    pub fn size(&self) -> usize {
        match self {
            McpAsk::Sample { system, turns, .. } => system.len().saturating_add(turns.iter().map(|t| t.text.len()).sum::<usize>()),
            McpAsk::Elicit { message, fields } => {
                message.len().saturating_add(fields.iter().map(|f| f.title.len().saturating_add(f.about.len())).sum::<usize>())
            }
        }
    }
}

impl fmt::Debug for McpAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            McpAsk::Sample { turns, max_tokens, .. } => write!(f, "Sample(<{} turns, {} bytes>, max_tokens {max_tokens})", turns.len(), self.size()),
            McpAsk::Elicit { fields, .. } => write!(f, "Elicit(<{} fields, {} bytes>)", fields.len(), self.size()),
        }
    }
}

/// A turn of what a server asks a model: the person's side (`user`), or the model's.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTurn {
    pub assistant: bool,
    pub text: String,
}

impl fmt::Debug for McpTurn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "McpTurn({}, <{} bytes>)", if self.assistant { "assistant" } else { "user" }, self.text.len())
    }
}

/// A field of a form a server asks the person to fill in: one of a flat schema's properties.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct McpField {
    /// Its key in the answer.
    pub name: String,
    /// What it's called, as the server gave it (its name, when it gave none).
    pub title: String,
    pub about: String,
    pub kind: McpFieldKind,
    pub required: bool,
}

/// What a field takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum McpFieldKind {
    /// Text of `min` to `max` characters; `format` (`email`, `uri`, `date`, `date-time`) as the
    /// server named it.
    #[serde(rename_all = "camelCase")]
    Text {
        min: Option<u32>,
        max: Option<u32>,
        format: Option<String>,
    },
    /// A number, a whole one when `integer`, from `min` to `max`.
    Number {
        integer: bool,
        min: Option<Number>,
        max: Option<Number>,
    },
    Boolean,
    /// One of `options`, each shown as its name in `names` (the option itself, where none).
    Choice {
        options: Vec<String>,
        names: Vec<String>,
    },
}

impl Default for McpFieldKind {
    fn default() -> Self {
        McpFieldKind::Text { min: None, max: None, format: None }
    }
}

/// What MailCraft answers a server's [`McpAsk`]. A model's words may hold mail: the `Debug`
/// form gives only their size.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpAnswer {
    /// A model's answer to a [`McpAsk::Sample`], and which model gave it.
    Sampled { text: String, model: String },
    /// Not answered, and why (the server is told so as an error).
    Refused { why: String },
    /// The person's answer to a [`McpAsk::Elicit`]: sent (`content`, the form's fields),
    /// declined, or put aside.
    Elicited { action: McpAction, content: Value },
}

impl fmt::Debug for McpAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            McpAnswer::Sampled { text, model } => write!(f, "Sampled(<{} bytes>, {model})", text.len()),
            McpAnswer::Refused { why } => write!(f, "Refused({why})"),
            McpAnswer::Elicited { action, .. } => write!(f, "Elicited({action:?})"),
        }
    }
}

/// What the person did with a form a server asked them to fill in, as MCP names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpAction {
    /// Sent it, filled in.
    Accept,
    /// Said no.
    Decline,
    /// Put it aside, saying nothing (or no one was there to ask).
    Cancel,
}

impl McpAction {
    /// Its name in MCP.
    pub fn code(self) -> &'static str {
        match self {
            McpAction::Accept => "accept",
            McpAction::Decline => "decline",
            McpAction::Cancel => "cancel",
        }
    }
}
