//! The command registry for MailCraft's own AI (design C, slice 6): `list_commands` lists the
//! commands it may propose, and `run_command` proposes one, made once the person approves it or
//! under an Always allow rule that names it. Only a command Undo puts back, that doesn't act on
//! the window's selection, doesn't change a setting, doesn't ask with its params, and that an
//! outside agent could ask for at all ([`Session::assistant_exposed`]). Each names what it acts
//! on in its params (`crate::allowing::reach::TARGETS`), never what the window has open, so the
//! accounts it touches are known, and none may be one whose mail can't go to the chat's model.
//! Made, the command's own answer never goes to the model (commands don't filter by what an
//! account lets a model read): only that it ran, or the first line of why not.

use std::collections::BTreeSet;

use mailcraft_model::{AiTool, MessageKey};
use serde_json::{Value, json};

use super::*;
use crate::allowing::reach::{TARGETS, Target, target_of};
use crate::session::ai::assistant::changes::{Change, IDS_MOST};
use crate::session::ai::assistant::looking::said;
use crate::session::ai::assistant::tools::Outcome;

/// The tool that lists the commands, and the one that proposes running one.
pub(in crate::session::ai::assistant) const LIST_COMMANDS: &str = "list_commands";
pub(in crate::session::ai::assistant) const RUN_COMMAND: &str = "run_command";
/// The most a command's params take, in bytes; of a command's id, in characters.
const PARAMS_MOST: usize = 16 << 10;
const ID_MOST: usize = 100;
/// The most of a command's params its card shows, and of why it failed the model is told, in
/// characters.
const SHOWN_CHARS: usize = 200;
const WHY_CHARS: usize = 200;

/// `list_commands` and `run_command`, as the model is told them.
pub(in crate::session::ai::assistant) fn tools() -> Vec<AiTool> {
    vec![
        AiTool {
            name: LIST_COMMANDS.into(),
            description: "List the MailCraft commands you may propose with run_command: each one's id, what it does, and the params it takes. Each acts on what its params name, and Undo puts it back.".into(),
            schema: json!({"type": "object", "properties": {}}),
        },
        AiTool {
            name: RUN_COMMAND.into(),
            description: "Propose running a MailCraft command list_commands gave, with its params. The person approves it or not; nothing changes until they do. Name messages by the ids the tools gave. You hear whether it ran, not what it answered. Example: {\"command\": \"mail.editSubject\", \"params\": {\"key\": \"m0123456789\", \"subject\": \"Storyboard review, Thursday 2 pm\"}}.".into(),
            schema: json!({"type": "object", "properties": {
                "command": {"type": "string", "description": "The command's id, as list_commands gives it"},
                "params": {"type": "object", "description": "What it takes, as list_commands says ({} for nothing)"}},
                "required": ["command", "params"]}),
        },
    ]
}

/// A message `name` names in `chat`, there still: its key.
fn message_in(s: &mut Session, chat: &Chat, name: &str) -> Result<MessageKey, String> {
    let key =
        chat.message_named(name).ok_or_else(|| format!("`{}` isn't a message's id the tools gave", name.chars().take(80).collect::<String>()))?;
    s.shared_of(&key).map(|_| key).ok_or_else(|| format!("there's no message {name} (any more)"))
}

/// A string param, given.
fn given<'a>(params: &'a Value, name: &str) -> Result<&'a str, String> {
    params.get(name).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).ok_or_else(|| format!("`params.{name}` is required"))
}

impl Session {
    /// `list_commands`: those MailCraft's AI may propose, each with its label and params.
    pub(in crate::session::ai::assistant) fn tool_list_commands(&self) -> Outcome {
        let registry = self.registry();
        let rows: Vec<(String, Value)> = TARGETS
            .iter()
            .filter_map(|(id, _)| registry.get(id))
            .filter(|spec| crate::allowing::reach::unreachable_why(spec).is_none() && self.agent_command(spec.id).is_ok())
            .map(|spec| {
                let always = if crate::allowing::reach::coverable(spec) { "" } else { " (always asked)" };
                (
                    format!("{}: {}{always}. Params: {}", spec.id, spec.label, spec.params),
                    json!({"id": spec.id, "label": spec.label, "params": spec.params}),
                )
            })
            .collect();
        let (lines, data): (Vec<String>, Vec<Value>) = rows.into_iter().unzip();
        Outcome::ran(phrase!("List the commands"), Vec::new(), lines.join("\n"), json!({"commands": data}))
    }

    /// `run_command`'s `input` in `chat`, checked as the change it proposes: a command the
    /// assistant may be offered, its target named and there, and every account it names one whose
    /// mail may go to the chat's model.
    pub(in crate::session::ai::assistant) fn command_change_of(&mut self, chat: &Chat, input: &Value) -> Result<Change, String> {
        let id = input.get("command").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty());
        let id = id.ok_or("`command` is required: an id list_commands gives")?;
        if id.chars().count() > ID_MOST || id.chars().any(char::is_control) {
            return Err("`command` is a command's id, as list_commands gives it".into());
        }
        let params = match input.get("params") {
            None | Some(Value::Null) => json!({}),
            Some(p @ Value::Object(_)) => p.clone(),
            Some(_) => return Err("`params` is a JSON object".into()),
        };
        if serde_json::to_vec(&params).map_or(true, |p| p.len() > PARAMS_MOST) {
            return Err(format!("`params` takes at most {} KB", PARAMS_MOST >> 10));
        }
        let Some(target) = target_of(id) else {
            let why = self.assistant_exposed(id, &params).err().unwrap_or_else(|| format!("{id} isn't one list_commands gives"));
            return Err(why);
        };
        let (params, accounts, messages) = self.command_target(chat, target, params)?;
        let touches = self.command_touches(target, &params, messages.len());
        let profile = self.assistant_profile(chat).map_err(|e| said(&e))?;
        let kept: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).filter(|a| self.unreadable(a, &profile).is_some()).collect();
        if let Some(a) = crate::allowing::reach::hidden_in(&kept, &params, 0) {
            return Err(format!("account {a}'s mail may not go to this chat's model, so a command can't name it"));
        }
        for a in &accounts {
            self.readable_by(chat, a)?;
        }
        let label = self.assistant_exposed(id, &params)?;
        Ok(Change::Command { id: id.to_string(), label, params, accounts, messages, touches })
    }

    /// `params` with what `target` names checked and, for messages, their ids given as keys:
    /// those params, the accounts they touch, and the messages, by key.
    fn command_target(&mut self, chat: &Chat, target: Target, params: Value) -> Result<(Value, BTreeSet<String>, Vec<String>), String> {
        let one = |a: &str| BTreeSet::from([a.to_string()]);
        match target {
            Target::Account(name) | Target::Inbox(name) => {
                let a = given(&params, name)?;
                self.account(a).ok_or_else(|| format!("there's no account {a}"))?;
                let accounts = one(a);
                Ok((params, accounts, Vec::new()))
            }
            Target::Folder => {
                let (a, f) = (given(&params, "account")?, given(&params, "folder")?);
                self.folder(a, f).ok_or_else(|| format!("there's no folder {f} in account {a}"))?;
                let accounts = one(a);
                Ok((params, accounts, Vec::new()))
            }
            Target::Message(name) => {
                let key = message_in(self, chat, given(&params, name)?)?;
                let mut with = params;
                with[name] = json!(key.to_id());
                Ok((with, one(&key.account), vec![key.to_id()]))
            }
            Target::Messages(name) => {
                let names = params.get(name).and_then(Value::as_array).ok_or_else(|| format!("`params.{name}` is a list of messages' ids"))?;
                if names.is_empty() || names.len() > IDS_MOST {
                    return Err(format!("name between 1 and {IDS_MOST} messages"));
                }
                let mut keys: Vec<MessageKey> = Vec::new();
                for n in names {
                    let key = message_in(self, chat, n.as_str().ok_or("each message's id is a string")?)?;
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                let ids: Vec<String> = keys.iter().map(MessageKey::to_id).collect();
                let mut with = params;
                with[name] = json!(ids);
                Ok((with, keys.into_iter().map(|k| k.account).collect(), ids))
            }
            Target::Event => {
                let uid = given(&params, "uid")?;
                let (account, guests) = self
                    .find_event(uid)
                    .map(|(a, e)| (a.to_string(), !e.event.attendees.is_empty()))
                    .ok_or_else(|| format!("there's no event {uid}"))?;
                // A meeting with others: moved, its guests would be mailed an update (and moved
                // back, again). MailCraft's AI tells no one, as its own event changes don't.
                let at = params.get("occurrence").and_then(Value::as_i64);
                if guests || at.and_then(|at| self.occurrence_event(uid, at)).is_some_and(|e| !e.attendees.is_empty()) {
                    return Err(format!(
                        "{uid} is a meeting with others: they'd be told, and MailCraft's AI tells no one; the person moves it in the calendar"
                    ));
                }
                Ok((params, one(&account), Vec::new()))
            }
            Target::ContactGroup => {
                let uid = given(&params, "uid")?;
                let account = self.find_person(uid).filter(|p| p.card.is_group()).map(|p| p.account.to_string());
                let account = account.ok_or_else(|| format!("there's no contact group {uid}"))?;
                Ok((params, one(&account), Vec::new()))
            }
        }
    }

    /// How many messages a command aimed at `target` with `params` (naming `named`) may change,
    /// for Always allow's cap on a run: a folder's or an Inbox's, every one in it (as the server
    /// counts them, or as kept here, the more); the messages named, else; none of an event or a
    /// contact group.
    fn command_touches(&mut self, target: Target, params: &Value, named: usize) -> usize {
        let folder = match target {
            Target::Folder => params
                .get("account")
                .and_then(Value::as_str)
                .zip(params.get("folder").and_then(Value::as_str))
                .map(|(a, f)| (a.to_string(), f.to_string())),
            Target::Inbox(name) => params.get(name).and_then(Value::as_str).and_then(|a| {
                self.account(a).and_then(|acc| acc.folder(mailcraft_model::FolderRole::Inbox)).map(|f| (a.to_string(), f.path.clone()))
            }),
            Target::Account(_) | Target::Message(_) | Target::Messages(_) | Target::Event | Target::ContactGroup => return named,
        };
        let Some((account, path)) = folder else { return named };
        let counted = self.folder(&account, &path).map_or(0, |f| f.total as usize);
        counted.max(self.folder_state(&account, &path).messages.len())
    }

    /// Command `id` (`label`) run with `params`, approved: that it ran, or the first line of why
    /// not. What it answered stays here.
    pub(in crate::session::ai::assistant) fn command_made(&mut self, id: &str, label: &str, params: &Value) -> Result<String, String> {
        match self.run(id, params) {
            Ok(_) => Ok(format!("Done: {label} ran.")),
            Err(e) => {
                let why = said(&e);
                Err(why.lines().next().unwrap_or_default().chars().take(WHY_CHARS).collect())
            }
        }
    }
}

/// What a command's card says it does.
pub(in crate::session::ai::assistant) fn card_line(label: &str, params: &Value) -> Phrase {
    let shown = params.to_string();
    let cut: String = shown.chars().take(SHOWN_CHARS).collect();
    let more = if cut.len() < shown.len() { "…" } else { "" };
    phrase!("Run “{command}” with {params}", command = Part::Command(label.to_string()), params = format!("{cut}{more}"))
}
