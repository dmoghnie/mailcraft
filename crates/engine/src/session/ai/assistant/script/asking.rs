//! A script's questions to the model: `ask(question)` or `ask(question, text)`, for what code
//! can't judge (does this message ask for a quote?). The chat's own model is asked, which may
//! read every account whose mail the chat holds, as a question of its own with nothing else of
//! the chat; the script waits for its answer as for a message to download. Asked with a JSON
//! Schema (`ask(question, text, schema)`), the model answers through its server's structured
//! output, and the script gets data kept to the schema ([`schema`]).

use mailcraft_model::AiChat;

use super::*;

mod schema;

/// The function's name, as a script calls it.
pub(in super::super) const ASK: &str = "ask";
/// The most questions a script asks: each takes the model's time.
const ASKS_MOST: usize = 20;
/// The longest question, in characters.
const QUESTION_MOST: usize = 2_000;
/// The most of a text asked about, in characters, when the model takes in more.
const TEXT_MOST: usize = 60_000;
/// What the record of what went where says a script's question was for.
const PURPOSE: &str = "assistant script";
/// What the model asked is told.
const SYSTEM: &str = "A script MailCraft's assistant wrote asks you a question, about the text it gives when it gives one. Answer briefly and plainly: only the answer, with nothing before or after it.";
/// What the model asked for data is told.
const SYSTEM_DATA: &str = "A script MailCraft's assistant wrote asks you a question, about the text it gives when it gives one. Answer with JSON that keeps to the schema you're given, and nothing else.";

/// What a script asking with `input` (its question, and its schema if one) gets of the model's
/// answer `text`: the text, or the data the schema asked for; and how its card shows it. Why
/// not, when the answer doesn't keep to the schema.
pub(super) fn answer_value(input: &Value, text: &str) -> Result<(Value, String), String> {
    match input.get("schema") {
        Some(s) => schema::answer_of(s, text).map(|v| {
            let shown = v.to_string();
            (v, shown)
        }),
        None => Ok((Value::String(text.trim().to_string()), text.trim().to_string())),
    }
}

/// The fuzzer's: what a script asking with `schema` gets of the model's answer `text`, or why
/// not; a schema a script can't ask with refused first.
#[doc(hidden)]
pub fn script_answer_against(schema: &Value, text: &str) -> Result<Value, String> {
    schema::asked(schema)?;
    schema::answer_of(schema, text)
}

impl Session {
    /// `ask` from `script`, as call `made`: the chat's model asked, the script waiting for its
    /// answer; or why it can't be asked. Its run shows under the script's card.
    pub(super) fn script_ask(&mut self, chat: &mut Chat, profile: &AiProfile, script: &Script, made: AiToolCall) -> Result<Answer, Wait> {
        let parent = script.call.id.clone();
        let asked = chat.runs.iter().filter(|r| r.part_of.as_deref() == Some(parent.as_str()) && r.tool == ASK).count();
        let question = made.input.get("question").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        let text = made.input.get("text").and_then(Value::as_str).unwrap_or_default();
        let what = phrase!("Ask {model}: {question}", model = profile.name.as_str(), question = question.chars().take(80).collect::<String>());
        let schema = made.input.get("schema").map(schema::asked).transpose();
        let refused = if asked >= ASKS_MOST {
            Some(format!("a script asks at most {ASKS_MOST} questions"))
        } else if question.is_empty() {
            Some("ask(question) takes the question to ask".to_string())
        } else {
            schema.as_ref().err().cloned()
        };
        let (state, result, wait) = match refused {
            Some(why) => (RunState::Failed, why, None),
            None => {
                let q = self.script_question(chat, profile, question, text, schema.ok().flatten());
                self.ai.assistant.script_asks.insert(q, (chat.id.clone(), parent.clone()));
                (RunState::Waiting, String::new(), Some(q))
            }
        };
        let run = ToolRun {
            script_owner: None,
            script_base: None,
            call: made.id,
            tool: ASK.into(),
            state,
            what: what.text(),
            line: what.worded(),
            messages: Vec::new(),
            found: Vec::new(),
            result: result.clone(),
            part_of: Some(parent),
            input: Value::Null,
            by_always: false,
            undone: false,
            next_model: None,
        };
        match chat.run_mut(&run.call) {
            Some(r) => *r = run,
            None => chat.runs.push(run),
        }
        match wait {
            Some(q) => Err(Wait::Answer(q)),
            None => Ok(Answer::Failed(result)),
        }
    }

    /// Ask `profile` `question` about `text`, cut to what it takes in beside its answer, kept to
    /// `schema` when given: the question's id.
    fn script_question(&mut self, chat: &Chat, profile: &AiProfile, question: &str, text: &str, schema: Option<Value>) -> u64 {
        let question = cut(question, QUESTION_MOST);
        let answer = profile.max_tokens.max(1);
        // A token for every three bytes, and a character takes up to four.
        let room = usize::try_from(profile.takes_in().saturating_sub(answer)).unwrap_or(0).saturating_mul(3) / 4;
        let schema_len = schema.as_ref().map_or(0, |s| s.to_string().len());
        let room = room.saturating_sub(SYSTEM_DATA.len().saturating_add(question.len()).saturating_add(schema_len));
        let text = cut(text, room.min(TEXT_MOST));
        let said = if text.trim().is_empty() { question } else { format!("{question}\n\nThe text:\n{text}") };
        let asked = match schema {
            Some(schema) => AiChat { answer_schema: Some(schema), ..AiChat::ask(SYSTEM_DATA, &said, answer) },
            None => AiChat::ask(SYSTEM, &said, answer),
        };
        self.ai_ask_profile(profile, chat.accounts.clone(), PURPOSE, asked, false)
    }
}
