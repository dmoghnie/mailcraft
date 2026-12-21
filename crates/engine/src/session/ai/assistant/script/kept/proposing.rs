//! What `keep_script` proposes: a new script, or an edit of one kept, held to the definition
//! its revision names.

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

impl Session {
    pub(in crate::session::ai::assistant) fn script_base(&mut self, input: &Value) -> Option<String> {
        self.kept_load();
        let name = input["name"].as_str()?.trim();
        let k = self.kept_loaded().iter().find(|k| k.name == name)?;
        k.revision()
    }

    /// What `keep_script` proposes, checked: a new name, code that compiles.
    pub(in crate::session::ai::assistant) fn keep_of(&mut self, chat: &str, input: &Value) -> Result<KeptScript, String> {
        let mut s = checked(keep_input(input))?;
        super::secrets::literal_refused(&s.code)?;
        s.origin_chat = Some(chat.to_owned());
        self.kept_load();
        let replace = input.get("replace").and_then(Value::as_bool).unwrap_or(false);
        if let Some(expected) = input.get("revision") {
            let current = self.script_base(input);
            if !replace || current.is_none() || expected.as_str() != current.as_deref() {
                return Err("The saved script changed or its revision is invalid. Read it again before editing.".into());
            }
        }
        if let Some(existing) = self.kept_loaded().iter().find(|k| k.name == s.name) {
            if !replace {
                return Err(format!("{} is kept already. To propose editing it, use the same name with replace=true.", s.name));
            }
            if input.get("revision").is_none() {
                return Err("Read the saved definition with inspect-script and include its revision before proposing an edit.".into());
            }
            s.off = existing.off;
        } else if replace {
            return Err(format!("no script named {} is kept to replace", s.name));
        }
        Ok(s)
    }
}
