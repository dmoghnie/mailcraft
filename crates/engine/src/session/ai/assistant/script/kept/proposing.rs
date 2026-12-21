//! What `keep_script` proposes: a new script, or an edit of one kept, held to the definition
//! its revision names. A chat that edits a script it kept itself names none (issue #227): what
//! it kept last is the definition it knows, and while that's still what's kept, no one else
//! changed it. A chat spent its steps reading its own script again after each edit, or failed
//! with the revision it read before its last one.

use super::*;

/// A kept script as `keep_script` was called with, and the code's own lines.
fn keep_input(input: &Value) -> KeptScript {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let params = input
        .get("params")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |ps| ps.iter().filter_map(|p| serde_json::from_value::<ScriptParam>(p.clone()).ok()).collect());
    KeptScript {
        name: s("name"),
        about: s("about"),
        params,
        code: s("script"),
        off: false,
        pinned: false,
        agent_created: true,
        creator: ScriptCreator::Assistant,
        ..Default::default()
    }
}

/// The revision of what `chat` last kept under `name` itself, by a `keep_script` of its own the
/// person approved: the definition as that call gave it. None: it kept none by that name.
fn own_revision(chat: &Chat, name: &str) -> Option<String> {
    let calls = chat.turns.iter().rev().filter(|t| t.turn.role == AiRole::Assistant).flat_map(|t| t.turn.calls.iter().rev());
    let kept = calls
        .filter(|c| c.name == KEEP_SCRIPT && c.input.get("name").and_then(Value::as_str).map(str::trim) == Some(name))
        .find(|c| chat.run(&c.id).is_some_and(|r| r.state == RunState::Done))?;
    checked(keep_input(&kept.input)).ok()?.revision()
}

impl Session {
    pub(in crate::session::ai::assistant) fn script_base(&mut self, input: &Value) -> Option<String> {
        self.kept_load();
        let name = input["name"].as_str()?.trim();
        let k = self.kept_loaded().iter().find(|k| k.name == name)?;
        k.revision()
    }

    /// What `keep_script` proposes in `chat`, checked: a new name, code that compiles. An edit
    /// names the revision it read (`inspect-script`), which must be the one kept now; one of a
    /// script the chat kept itself, still as it kept it, needs none, and one it names from
    /// before its own last edit is let pass. Changed by anyone else since, it's refused.
    pub(in crate::session::ai::assistant) fn keep_of(&mut self, chat: &Chat, input: &Value) -> Result<KeptScript, String> {
        let mut s = checked(keep_input(input))?;
        super::secrets::literal_refused(&s.code)?;
        s.origin_chat = Some(chat.id.clone());
        self.kept_load();
        let replace = input.get("replace").and_then(Value::as_bool).unwrap_or(false);
        let current = self.script_base(input);
        // The chat's own, as it left it: the latest revision is the one it knows.
        let own = current.is_some() && own_revision(chat, &s.name) == current;
        if let Some(expected) = input.get("revision")
            && (!replace || current.is_none() || (expected.as_str() != current.as_deref() && !own))
        {
            return Err("The saved script changed or its revision is invalid. Read it again before editing.".into());
        }
        if let Some(existing) = self.kept_loaded().iter().find(|k| k.name == s.name) {
            if !replace {
                return Err(format!("{} is kept already. To propose editing it, use the same name with replace=true.", s.name));
            }
            if input.get("revision").is_none() && !own {
                return Err("Read the saved definition with inspect-script and include its revision before proposing an edit.".into());
            }
            s.off = existing.off;
        } else if replace {
            return Err(format!("no script named {} is kept to replace", s.name));
        }
        Ok(s)
    }
}
