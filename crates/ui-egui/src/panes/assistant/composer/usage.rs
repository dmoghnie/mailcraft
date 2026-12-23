//! What the chat's latest question took of its model's window, and where its model is, in a
//! compact line beside Send ("30k of 115k · openrouter.ai"). Where the pane is too narrow for
//! it, where the model is stays in sight (fork issue 193: the mail goes there) and the tokens
//! give way: what was used without the window ("30k · openrouter.ai"), then the provider alone.
//! The exact figures, the model and its address, and what the latest reply used (`turns/usage`)
//! are in its tooltip and, clicked or opened with the keyboard (it's a button: Space or Enter),
//! in a small panel under it (the whole line was a sentence that a narrow pane cut short, its
//! numbers ungrouped).

use egui::{RichText, Ui};
use mailcraft_engine::{AiProfile, Chat, Session};

use super::super::{AssistantUi, pickers};
use crate::UiState;
use crate::theme::Tokens;

/// The context line: compact, with its details on hover and in the panel it opens.
pub(in crate::panes::assistant) fn show(s: &Session, st: &UiState, ui: &mut Ui, chat: Option<&Chat>) {
    let t = st.tokens;
    let Some(line) = line(s, &st.assistant, chat) else { return };
    let ink = if line.full { t.warn } else { t.dim };
    let details = line.details.join("\n");
    // Where the whole line doesn't fit (a narrow pane, Steer and Queue beside it), the widest
    // of its shorter forms that does: each still says where the model is.
    let font = egui::TextStyle::Small.resolve(ui.style());
    let room = ui.available_width() - 2.0 * ui.spacing().button_padding.x;
    let fits = |text: &str| ui.painter().layout_no_wrap(text.to_string(), font.clone(), ink).size().x <= room;
    let shown = widest(&line.forms, fits);
    let button = egui::Button::new(RichText::new(shown).small().color(ink)).frame(false).truncate();
    let r = ui.add(button).on_hover_text(&details);
    ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(details.as_str()));
    crate::menus::drop_down(&r).show(|ui| panel(ui, &t, &line.details));
}

/// The line, its details and whether the window is nearly full.
struct Line {
    /// How it's said, the widest first: the whole, then shorter forms for a narrow pane.
    forms: Vec<String>,
    details: Vec<String>,
    full: bool,
}

/// The first of `forms` (the widest first) that `fits`; none fitting, the last, the shortest.
fn widest(forms: &[String], fits: impl Fn(&str) -> bool) -> String {
    forms.iter().find(|f| fits(f.as_str())).or(forms.last()).cloned().unwrap_or_default()
}

/// How the line is said, the widest first: the tokens (`tokens`: in full, and what was used
/// alone) and where the model is (`server`); then, for a narrow pane, what was used and the
/// server; then the server alone. Where the model is stays in every form that has one.
fn forms(tokens: Option<(String, String)>, server: Option<String>) -> Vec<String> {
    match (tokens, server) {
        (Some((full, used)), Some(server)) => vec![format!("{full} · {server}"), format!("{used} · {server}"), server],
        (Some((full, used)), None) => vec![full, used],
        (None, Some(server)) => vec![server],
        (None, None) => Vec::new(),
    }
}

/// The line for chat `chat` (none: a new one, as picked for it), when there's something to say:
/// a model to ask, or a question asked.
fn line(s: &Session, a: &AssistantUi, chat: Option<&Chat>) -> Option<Line> {
    let model = model(s, a, chat);
    let latest = chat.and_then(|c| s.latest_chat_trace(&c.id));
    let context = latest.and_then(|r| r.context.as_ref());
    let mut tokens = None;
    let mut details = Vec::new();
    let mut full = false;
    if let Some(context) = context {
        // A server that reuses what it read before (Ollama) counts only what's new, so a count
        // below the estimate gives way to the estimate.
        let counted = context.reported_input.filter(|n| *n >= context.estimated_input);
        let used = counted.unwrap_or(context.estimated_input);
        let capacity = u64::from(context.window.saturating_sub(context.output_reserve));
        full = used.saturating_mul(10) >= capacity.saturating_mul(9);
        let estimate = if counted.is_some() { "" } else { "≈" };
        let taken = format!("{estimate}{}", short(used));
        let whole = tf!("{used} of {capacity}", used = taken, capacity = short(capacity));
        let whole = if full { format!("{} · {whole}", tl!("Context nearly full")) } else { whole };
        tokens = Some((whole, taken));
        let exact = format!("{estimate}{}", crate::i18n::number(used));
        details.push(tf!("Latest input: {used} / {capacity} tokens", used = exact, capacity = crate::i18n::number(capacity)));
        if context.turns_omitted > 0 {
            details.push(tf!("Earlier turns summarized: {n}", n = context.turns_omitted));
        }
    }
    let server = model.as_ref().map(|p| mailcraft_engine::ai_server(&p.endpoint.url));
    if let Some(p) = &model {
        details.push(format!("{} · {}", p.name, p.endpoint.model));
        details.push(pickers::where_it_is(p));
        details.push(p.endpoint.url.clone());
    }
    // What the chat's latest reply used: its tokens, cost, limit, time and fallbacks.
    if let Some(r) = latest {
        details.push(tl!("Usage").to_string());
        details.extend(super::super::turns::usage::lines(s, r));
    }
    let forms = forms(tokens, server);
    (!forms.is_empty()).then_some(Line { forms, details, full })
}

/// The model chat `chat` asks (none: a new one's, as picked for it), when one may be.
fn model(s: &Session, a: &AssistantUi, chat: Option<&Chat>) -> Option<AiProfile> {
    let mut new = Chat::default();
    new.profile.clone_from(&a.profile);
    s.assistant_model(chat.unwrap_or(&new)).ok()
}

/// The details, a line each, in the panel the line opens.
fn panel(ui: &mut Ui, t: &Tokens, details: &[String]) {
    ui.set_max_width(crate::sizes::DIALOG_S);
    for d in details {
        ui.add(egui::Label::new(RichText::new(d).small().color(t.text)).wrap());
    }
}

/// `n` tokens in a few figures: as it is under a thousand, in thousands ("30k") under a
/// million, else in millions with a decimal ("1.2M"). The SI prefixes read alike in every language
/// MailCraft has; the decimal sign is the language's.
pub(crate) fn short(n: u64) -> String {
    const K: u64 = 1_000;
    const M: u64 = 1_000_000;
    if n < K {
        return crate::i18n::number(n);
    }
    let thousands = n.saturating_add(K / 2) / K;
    if thousands < K {
        return format!("{thousands}k");
    }
    let tenths = n.saturating_add(M / 20) / (M / 10);
    let point = if crate::i18n::number(K).contains(',') { "." } else { "," };
    format!("{}{point}{}M", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the model is stays in sight as the pane narrows: the tokens give way first, and
    /// the provider is what's left (fork issue 193).
    #[test]
    fn the_provider_stays_in_the_line_as_it_narrows() {
        let said = forms(Some(("≈30k of 115k".into(), "≈30k".into())), Some("openrouter.ai".into()));
        assert_eq!(said, ["≈30k of 115k · openrouter.ai", "≈30k · openrouter.ai", "openrouter.ai"]);
        assert!(said.iter().all(|f| f.contains("openrouter.ai")), "{said:?}");
        let within = |most: usize| widest(&said, |f| f.chars().count() <= most);
        assert_eq!(within(40), "≈30k of 115k · openrouter.ai", "all of it where it fits");
        assert_eq!(within(22), "≈30k · openrouter.ai");
        assert_eq!(within(14), "openrouter.ai");
        assert_eq!(within(3), "openrouter.ai", "cut short by its button, never left out");
        // Nothing asked yet: where the model is, alone. No model to ask: the tokens.
        assert_eq!(forms(None, Some("localhost:11434".into())), ["localhost:11434"]);
        assert_eq!(forms(Some(("1k of 29k".into(), "1k".into())), None), ["1k of 29k", "1k"]);
        assert!(widest(&[], |_| true).is_empty());
    }
}
