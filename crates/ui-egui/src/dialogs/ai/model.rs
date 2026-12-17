//! Add or change a model MailCraft's own AI may ask (AI settings): its server, the
//! format it speaks, the model, and its key, which goes to the keychain; what it may use, in
//! tokens and, where its prices are given, in money.

use crate::menus::Choices as _;
use mailcraft_engine::model::{AiApi, AiEffort, Secret};
use mailcraft_engine::{AiProfile, REPLY_SECONDS_LOCAL, REPLY_SECONDS_MOST, ai_url_is_local, money_of_text, money_said};

use super::*;

/// Servers whose address and format are known, to fill in: three that run on this computer (at
/// their own ports), then cloud providers, at the address where each speaks its own format or
/// OpenAI's. Their names are their own, in every language.
const KNOWN: [(&str, AiApi, &str); 9] = [
    ("Ollama", AiApi::Ollama, "http://localhost:11434"),
    ("LM Studio", AiApi::OpenAi, "http://localhost:1234/v1"),
    ("llama.cpp", AiApi::OpenAi, "http://localhost:8080/v1"),
    ("OpenAI", AiApi::OpenAi, "https://api.openai.com/v1"),
    ("Anthropic", AiApi::Anthropic, "https://api.anthropic.com/v1"),
    ("Google Gemini", AiApi::OpenAi, "https://generativelanguage.googleapis.com/v1beta/openai"),
    ("xAI", AiApi::OpenAi, "https://api.x.ai/v1"),
    ("Mistral", AiApi::OpenAi, "https://api.mistral.ai/v1"),
    ("OpenRouter", AiApi::OpenAi, "https://openrouter.ai/api/v1"),
];

/// What the dialog holds while it's open.
#[derive(Clone, Debug, Default)]
pub struct AiModelForm {
    /// The profile changed; none for a new one.
    pub id: Option<String>,
    pub name: String,
    pub api: AiApi,
    pub url: String,
    pub model: String,
    /// A key typed in, to keep (its `Debug` is redacted); empty keeps the one kept.
    pub key: Secret,
    /// A key is kept for the profile already.
    pub has_key: bool,
    /// The kept key is to be forgotten.
    pub forget_key: bool,
    /// The longest answer, in tokens, as typed.
    pub max_tokens: String,
    /// What the model takes in at once, in tokens, as typed (empty: as at first).
    pub context: String,
    /// The share of that a chat is compacted at, in percent, as typed (empty: as at first).
    pub compact_at: String,
    /// Its temperature, as typed (empty: the model's own).
    pub temperature: String,
    /// How much it thinks; none: as the model does.
    pub effort: Option<AiEffort>,
    /// The most tokens it may use in a month, and in a day, as typed (empty: no limit).
    pub budget: String,
    pub daily: String,
    /// What a million tokens read and written cost, as typed (both empty: not known).
    pub price_read: String,
    pub price_written: String,
    /// What a million read from the provider's cache, and written to it, cost, as typed (empty:
    /// as a million read).
    pub price_cache_read: String,
    pub price_cache_written: String,
    /// The most it may cost in a month, a day and one reply, as typed (empty: no limit).
    pub spend_month: String,
    pub spend_day: String,
    pub spend_reply: String,
    /// The longest a reply of the assistant goes on by itself, in minutes, as typed (empty: as
    /// usual for where the model is).
    pub reply_minutes: String,
    /// The profile asked instead when this one fails.
    pub fallback: Option<String>,
    /// The assistant may run scripts it writes with it.
    pub scripts: bool,
    pub error: Option<String>,
}

impl AiModelForm {
    /// A profile, to change.
    pub fn of(p: &AiProfile) -> AiModelForm {
        AiModelForm {
            id: Some(p.id.clone()),
            name: p.name.clone(),
            api: p.endpoint.api,
            url: p.endpoint.url.clone(),
            model: p.endpoint.model.clone(),
            has_key: p.has_key,
            max_tokens: p.max_tokens.to_string(),
            context: if p.context > 0 { p.context.to_string() } else { String::new() },
            compact_at: p.compact_at.map(|n| n.to_string()).unwrap_or_default(),
            temperature: p.temperature.map(|t| (f64::from(t) / 100.0).to_string()).unwrap_or_default(),
            effort: p.effort,
            budget: p.budget.map(|b| b.to_string()).unwrap_or_default(),
            daily: p.daily.map(|b| b.to_string()).unwrap_or_default(),
            price_read: p.prices.map(|pr| money_said(pr.read)).unwrap_or_default(),
            price_written: p.prices.map(|pr| money_said(pr.written)).unwrap_or_default(),
            price_cache_read: p.prices.and_then(|pr| pr.cache_read).map(money_said).unwrap_or_default(),
            price_cache_written: p.prices.and_then(|pr| pr.cache_written).map(money_said).unwrap_or_default(),
            spend_month: p.spend_month.map(money_said).unwrap_or_default(),
            spend_day: p.spend_day.map(money_said).unwrap_or_default(),
            spend_reply: p.spend_reply.map(money_said).unwrap_or_default(),
            reply_minutes: p.reply_minutes.map(|m| m.to_string()).unwrap_or_default(),
            fallback: p.fallback.clone(),
            scripts: p.scripts,
            ..AiModelForm::default()
        }
    }

    fn ready(&self) -> bool {
        [&self.name, &self.url, &self.model].iter().all(|f| !f.trim().is_empty())
    }

    /// `ai.saveProfile`'s params: a key only when one is typed or forgotten, so one kept stays.
    fn params(&self) -> serde_json::Value {
        let api = match self.api {
            AiApi::OpenAi => "openAi",
            AiApi::Anthropic => "anthropic",
            AiApi::Ollama => "ollama",
        };
        let mut p = json!({"name": self.name.trim(), "api": api, "url": self.url.trim(), "model": self.model.trim(), "fallback": self.fallback.clone().unwrap_or_default(), "scripts": self.scripts});
        if let Some(id) = &self.id {
            p["id"] = json!(id);
        }
        if let Ok(n) = self.max_tokens.trim().parse::<u64>() {
            p["maxTokens"] = json!(n);
        }
        let context = self.context.trim();
        if context.is_empty() {
            p["context"] = json!(0);
        } else if let Ok(n) = context.parse::<u64>() {
            p["context"] = json!(n);
        }
        // One that isn't a number goes as typed, for the engine to say what it should be.
        let temperature = self.temperature.trim().replace(',', ".");
        p["temperature"] = match temperature.parse::<f64>().ok().filter(|t| t.is_finite()) {
            _ if temperature.is_empty() => serde_json::Value::Null,
            Some(t) => json!(t),
            None => json!(temperature),
        };
        p["effort"] = json!(self.effort.map_or("default", AiEffort::code));
        // A number of tokens, or none; anything else is sent as typed, for the engine to refuse.
        let tokens = |typed: &str| match typed.trim() {
            "" => serde_json::Value::Null,
            t => t.parse::<u64>().map_or_else(|_| json!(t), |b| json!(b)),
        };
        p["budget"] = tokens(&self.budget);
        p["daily"] = tokens(&self.daily);
        p["replyMinutes"] = tokens(&self.reply_minutes);
        p["compactAt"] = tokens(&self.compact_at);
        self.money_params(&mut p);
        let key = self.key.0.trim();
        if !key.is_empty() {
            p["key"] = json!(key);
        } else if self.forget_key {
            p["key"] = json!("");
        }
        p
    }
}

impl AiModelForm {
    /// Its prices and spending limits into `p`, in millionths: an amount that isn't one is sent
    /// as typed, for the engine to refuse; one price left empty while the other is given is 0,
    /// and a cache's price left empty is the price read.
    fn money_params(&self, p: &mut serde_json::Value) {
        let money = |typed: &str| match typed.trim() {
            "" => serde_json::Value::Null,
            t => money_of_text(t).map_or_else(|| json!(t), |m| json!(m)),
        };
        let price = |typed: &str| if typed.trim().is_empty() { json!(0) } else { money(typed) };
        p["prices"] = match (self.price_read.trim(), self.price_written.trim()) {
            ("", "") => serde_json::Value::Null,
            (read, written) => json!({"read": price(read), "written": price(written),
                "cacheRead": money(&self.price_cache_read), "cacheWritten": money(&self.price_cache_written)}),
        };
        p["spendMonth"] = money(&self.spend_month);
        p["spendDay"] = money(&self.spend_day);
        p["spendReply"] = money(&self.spend_reply);
    }
}

pub(crate) fn draw(ui: &mut Ui, f: &mut AiModelForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(500.0);
    title(ui, t, if f.id.is_some() { "Change a model" } else { "Add a model" });
    if f.id.is_none() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tl!("Fill in for")).color(t.dim));
            for (name, api, url) in KNOWN {
                if ui.button(name).clicked() {
                    f.name = name.to_string();
                    f.api = api;
                    f.url = url.to_string();
                }
            }
        });
        ui.add_space(8.0);
    }
    let w = ui.available_width();
    let field = |ui: &mut Ui, label: &str| {
        ui.add_space(6.0);
        ui.label(RichText::new(label).color(t.text));
    };
    field(ui, tl!("Name"));
    ui.add(crate::widgets::line_edit(&mut f.name).desired_width(w));
    field(ui, tl!("Format"));
    // One a line: three in a row are wider than the dialog in some languages.
    for (api, label) in
        [(AiApi::OpenAi, tl!("OpenAI's, which most servers speak")), (AiApi::Anthropic, tl!("Anthropic's")), (AiApi::Ollama, tl!("Ollama's own"))]
    {
        ui.radio_value(&mut f.api, api, label);
    }
    field(ui, tl!("Address"));
    ui.add(crate::widgets::line_edit(&mut f.url).hint_text("https://api.example.com/v1").desired_width(w));
    ui.label(RichText::new(tl!("Up to its version, such as /v1. Plain http only to this computer")).color(t.faint).small());
    field(ui, tl!("Model"));
    ui.add(crate::widgets::line_edit(&mut f.model).desired_width(w));
    field(ui, tl!("API key"));
    let hint =
        if f.has_key && !f.forget_key { tl!("Kept in the keychain: type to change it") } else { tl!("None needed for a model on this computer") };
    ui.add(crate::widgets::line_edit(&mut f.key.0).password(true).hint_text(hint).desired_width(w));
    if f.has_key {
        ui.checkbox(&mut f.forget_key, tl!("Forget the key kept"));
    }
    field(ui, tl!("Longest answer, in tokens"));
    ui.add(crate::widgets::line_edit(&mut f.max_tokens).hint_text("4096").desired_width(120.0));
    field(ui, tl!("Takes in at once, in tokens"));
    let known = said_of(f, s);
    // Empty: what its server says, as MailCraft would use it.
    // Empty: what its server says, as MailCraft would use it; not asked yet, said so (Anthropic's
    // says nothing: MailCraft's own).
    let automatic = match known {
        Some(p) => p.automatic().min(p.ceiling().unwrap_or(u32::MAX)).to_string(),
        None if f.api == AiApi::Anthropic => mailcraft_engine::CONTEXT_AT_FIRST.to_string(),
        None => tl!("As its server says").to_string(),
    };
    ui.add(crate::widgets::line_edit(&mut f.context).hint_text(automatic).desired_width(120.0));
    server_said(ui, f, known, s, t);
    compaction(ui, f, t);
    tuning(ui, f, t);
    spending(ui, f, t);
    fallback(ui, f, s);
    ui.add_space(6.0);
    ui.checkbox(&mut f.scripts, tl!("Let it write and run scripts"));
    let scripts = tl!(
        "A script finds and reads mail, events, contacts, tasks and notes in one step rather than many. It runs inside MailCraft, with no files or network, and a change it calls for waits for your approval."
    );
    ui.add(egui::Label::new(RichText::new(scripts).color(t.faint).small()).wrap());
    let local = mailcraft_engine::ai_url_is_local(&f.url);
    let place = if f.url.trim().is_empty() {
        None
    } else if local {
        Some(tl!("On this computer or its network"))
    } else {
        Some(tl!("At a cloud provider: mail you let go to it leaves this computer"))
    };
    if let Some(place) = place {
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(place).color(t.dim)).wrap());
    }
    if let Some(e) = &f.error {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger)).wrap());
    }
    let ready = f.ready();
    let (ok, cancel) = buttons(ui, t, "Save", ready);
    if ok && ready {
        f.error = None;
        acts.push(Action::Submit("ai.saveProfile", f.params()));
    }
    !cancel
}

/// Its temperature and how much it thinks, each the model's own unless set.
fn tuning(ui: &mut Ui, f: &mut AiModelForm, t: &Tokens) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("Temperature")).color(t.text));
        ui.add(crate::widgets::line_edit(&mut f.temperature).hint_text(tl!("Its own")).desired_width(70.0));
        ui.add_space(16.0);
        ui.label(RichText::new(tl!("Thinking")).color(t.text));
        egui::ComboBox::from_id_salt("ai-model-thinking").selected_text(thinking(f.effort)).show_choices(ui, |ui| {
            for e in std::iter::once(None).chain(AiEffort::ALL.map(Some)) {
                ui.selectable_value(&mut f.effort, e, thinking(e));
            }
        });
    });
    let note = tl!("Not every model takes these: Test shows whether it does.");
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
    ui.add_space(6.0);
    ui.label(RichText::new(tl!("Tokens a month, at most")).color(t.text));
    ui.add(crate::widgets::line_edit(&mut f.budget).hint_text(tl!("No limit")).desired_width(120.0));
    ui.label(RichText::new(tl!("Tokens a day, at most")).color(t.text));
    ui.add(crate::widgets::line_edit(&mut f.daily).hint_text(tl!("No limit")).desired_width(120.0));
    let note = tl!("As its server counts them. Past them, the model it falls back to is asked instead.");
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
    reply_time(ui, f, t);
}

/// The profile the dialog changes, as saved, while its address and model are the ones typed:
/// what its server said is of those.
fn said_of<'a>(f: &AiModelForm, s: &'a Session) -> Option<&'a AiProfile> {
    let p = s.prefs.ai.profile(f.id.as_deref()?)?;
    let same =
        p.endpoint.api == f.api && p.endpoint.model == f.model.trim() && p.endpoint.url.trim_end_matches('/') == f.url.trim().trim_end_matches('/');
    same.then_some(p)
}

/// What the model's server said it takes in (fork issue 146), under the box, or why it
/// couldn't say; and a number typed past what it takes, said so.
fn server_said(ui: &mut Ui, f: &AiModelForm, known: Option<&AiProfile>, s: &Session, t: &Tokens) {
    let Some(p) = known else { return };
    let note = |ui: &mut Ui, text: String| ui.add(egui::Label::new(RichText::new(text).color(t.faint).small()).wrap());
    match p.limits {
        Some(l) if l.fixed && l.server.is_some() => {
            let n = l.server.unwrap_or_default();
            note(ui, tf!("Its server takes in {n} tokens at once, as it was started: MailCraft sends no more.", n = n));
        }
        Some(mailcraft_engine::model::ModelLimits { trained: Some(most), server: Some(set), .. }) => {
            note(ui, tf!("The model takes in up to {most} tokens; its own setting is {set}.", most = most, set = set));
        }
        Some(mailcraft_engine::model::ModelLimits { trained: Some(most), .. }) => {
            note(ui, tf!("The model takes in up to {most} tokens.", most = most));
        }
        Some(mailcraft_engine::model::ModelLimits { server: Some(set), .. }) => {
            note(ui, tf!("The model's own setting is {set} tokens.", set = set));
        }
        _ => {
            if let Some(e) = s.ai.limits_errors.get(&p.id) {
                note(ui, tf!("Its server couldn't say what the model takes in: {error}", error = e));
            }
        }
    }
    let typed = f.context.trim().parse::<u64>().ok();
    if let (Some(n), Some(most)) = (typed, p.ceiling())
        && n > u64::from(most)
    {
        let text = tf!("More than its server takes in: MailCraft uses {n}.", n = most);
        ui.add(egui::Label::new(RichText::new(text).color(t.warn).small()).wrap());
    }
}

/// The share of a chat's room (what the model takes in, less its answer and what every question
/// carries) that the chat is compacted at.
fn compaction(ui: &mut Ui, f: &mut AiModelForm, t: &Tokens) {
    ui.add_space(6.0);
    ui.label(RichText::new(tl!("Compact a chat at, in percent of its room")).color(t.text));
    let usual = mailcraft_engine::COMPACT_AT_FIRST.to_string();
    ui.add(crate::widgets::line_edit(&mut f.compact_at).hint_text(usual).desired_width(120.0));
    let note = tf!(
        "Its room is what the model takes in, less its longest answer and what MailCraft sends with every question. Once a chat fills this share, its start is left out, down to {fall} points below, and what it held is listed for the model. It stays out until the chat fills the share again, so a model on this computer reads only what's new. From {least} to {most}.",
        fall = mailcraft_engine::COMPACT_FALL,
        least = mailcraft_engine::COMPACT_AT_LEAST,
        most = mailcraft_engine::COMPACT_AT_MOST
    );
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
}

/// The longest a reply goes on by itself: its hint the usual time for where the model is.
fn reply_time(ui: &mut Ui, f: &mut AiModelForm, t: &Tokens) {
    ui.add_space(6.0);
    let usual = if ai_url_is_local(&f.url) { REPLY_SECONDS_LOCAL } else { REPLY_SECONDS_MOST } / 60;
    ui.label(RichText::new(tl!("Minutes a reply may take, at most")).color(t.text));
    ui.add(crate::widgets::line_edit(&mut f.reply_minutes).hint_text(usual.to_string()).desired_width(120.0));
    let note = tl!(
        "Past it, a reply stops and asks you what to do next; time waiting for you doesn't count. Empty: 30 minutes for a model on this computer or its network, 15 for a cloud provider's."
    );
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
}

/// What it costs, and the most it may cost: a label and a field a row.
fn spending(ui: &mut Ui, f: &mut AiModelForm, t: &Tokens) {
    ui.add_space(6.0);
    let rows = [
        (tl!("Price of a million tokens read"), tl!("Not known"), &mut f.price_read),
        (tl!("Price of a million tokens written"), tl!("Not known"), &mut f.price_written),
        (tl!("Price of a million tokens read from the cache"), tl!("As tokens read"), &mut f.price_cache_read),
        (tl!("Price of a million tokens written to the cache"), tl!("As tokens read"), &mut f.price_cache_written),
        (tl!("Cost a month, at most"), tl!("No limit"), &mut f.spend_month),
        (tl!("Cost a day, at most"), tl!("No limit"), &mut f.spend_day),
        (tl!("Cost a reply, at most"), tl!("No limit"), &mut f.spend_reply),
    ];
    crate::widgets::Grid::new("ai-model-spending").num_columns(2).spacing([12.0, 4.0]).show(ui, |g| {
        for (label, hint, typed) in rows {
            g.cell(|ui| ui.label(RichText::new(label).color(t.text)));
            g.cell(|ui| ui.add(crate::widgets::line_edit(typed).hint_text(hint).desired_width(90.0)));
            g.end_row();
        }
    });
    let note = tl!(
        "In the currency you pay in, as its provider lists them; without prices, only tokens are counted. Past a month's or a day's cost, the model it falls back to is asked instead; a reply that costs more stops."
    );
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
}

/// How much a model thinks, as the dialog names it.
fn thinking(e: Option<AiEffort>) -> &'static str {
    match e {
        None => tl!("Its own"),
        Some(AiEffort::Off) => tl!("Off"),
        Some(AiEffort::Low) => tl!("Low"),
        Some(AiEffort::Medium) => tl!("Medium"),
        Some(AiEffort::High) => tl!("High"),
        Some(AiEffort::XHigh) => tl!("Extra high"),
        Some(AiEffort::Max) => tl!("Maximum"),
    }
}

/// The model asked instead when this one fails: none, or another.
fn fallback(ui: &mut Ui, f: &mut AiModelForm, s: &Session) {
    let others: Vec<&AiProfile> = s.prefs.ai.profiles.iter().filter(|p| Some(&p.id) != f.id.as_ref()).collect();
    if others.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(tl!("When it fails, ask"));
    let none = tl!("No other model");
    let shown = f.fallback.as_ref().and_then(|id| others.iter().find(|p| &p.id == id)).map_or(none, |p| p.name.as_str());
    egui::ComboBox::from_id_salt("ai-fallback").width(240.0).selected_text(shown).show_choices(ui, |ui| {
        if ui.selectable_label(f.fallback.is_none(), none).clicked() {
            f.fallback = None;
        }
        for p in &others {
            if ui.selectable_label(f.fallback.as_ref() == Some(&p.id), p.name.as_str()).clicked() {
                f.fallback = Some(p.id.clone());
            }
        }
    });
}
