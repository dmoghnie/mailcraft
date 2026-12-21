//! What the chat's latest question took of its model's window, and where its model is, in a
//! compact line beside Send ("30k of 115k · openrouter.ai"): where the pane is too narrow for
//! it, the tokens alone ("30k of 115k"), never cut short. The exact figures, the model and its address are in its tooltip and, clicked,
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
    // Where the whole line doesn't fit (a narrow pane, Steer and Queue beside it), its first
    // part: the tokens, or where the model is when nothing was asked yet.
    let font = egui::TextStyle::Small.resolve(ui.style());
    let room = ui.available_width() - 2.0 * ui.spacing().button_padding.x;
    let fits = |text: &str| ui.painter().layout_no_wrap(text.to_string(), font.clone(), ink).size().x <= room;
    let shown = if fits(&line.compact.join(" · ")) { line.compact.join(" · ") } else { line.compact.first().cloned().unwrap_or_default() };
    let button = egui::Button::new(RichText::new(shown).small().color(ink)).frame(false).truncate();
    let r = ui.add(button).on_hover_text(&details);
    ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(details.as_str()));
    crate::menus::drop_down(&r).show(|ui| panel(ui, &t, &line.details));
}

/// The line, its details and whether the window is nearly full.
struct Line {
    /// Its parts, the first said alone where the whole doesn't fit.
    compact: Vec<String>,
    details: Vec<String>,
    full: bool,
}

/// The line for chat `chat` (none: a new one, as picked for it), when there's something to say:
/// a model to ask, or a question asked.
fn line(s: &Session, a: &AssistantUi, chat: Option<&Chat>) -> Option<Line> {
    let model = model(s, a, chat);
    let context = chat.and_then(|c| s.latest_chat_trace(&c.id)).and_then(|r| r.context.as_ref());
    let mut compact = Vec::new();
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
        let tokens = tf!("{used} of {capacity}", used = format!("{estimate}{}", short(used)), capacity = short(capacity));
        compact.push(if full { format!("{} · {tokens}", tl!("Context nearly full")) } else { tokens });
        let exact = format!("{estimate}{}", crate::i18n::number(used));
        details.push(tf!("Latest input: {used} / {capacity} tokens", used = exact, capacity = crate::i18n::number(capacity)));
        if context.turns_omitted > 0 {
            details.push(tf!("Earlier turns summarized: {n}", n = context.turns_omitted));
        }
    }
    if let Some(p) = &model {
        compact.push(mailcraft_engine::ai_server(&p.endpoint.url).to_string());
        details.push(format!("{} · {}", p.name, p.endpoint.model));
        details.push(pickers::where_it_is(p));
        details.push(p.endpoint.url.clone());
    }
    (!compact.is_empty()).then_some(Line { compact, details, full })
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
