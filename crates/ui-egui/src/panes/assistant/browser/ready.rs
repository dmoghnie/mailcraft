//! Whether a local browser is ready, said beside the pickers that choose one (AI settings' and a
//! chat's) with what fixes it. Checked when a picker opens or its browsers change, never before
//! a run: the engine asks the network layer, which starts no browser.

use egui::{RichText, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::model::job::{BrowserReadiness, BrowserTarget};
use serde_json::json;

use crate::Action;
use crate::icons::{self, Icon};
use crate::theme::Tokens;

/// Whether what `id` names is drawn this frame after a frame without it: a picker or a
/// settings section just opened. Called each frame it's drawn.
fn opened(ui: &Ui, id: egui::Id) -> bool {
    let frame = ui.ctx().cumulative_frame_nr();
    let last = ui.data(|d| d.get_temp::<u64>(id));
    ui.data_mut(|d| d.insert_temp(id, frame));
    last.is_none_or(|last| last.saturating_add(1) < frame)
}

/// Check the local browsers when what `id` names opens, and again while it's open once they
/// change in AI settings (a debugging endpoint or an alternate saved): once for each change,
/// as the check sent then looks at the new ones. Typing in a field sends nothing until it's saved.
pub(crate) fn check_when_due(s: &Session, ui: &Ui, id: egui::Id, acts: &mut Vec<Action>) {
    // `opened` is asked first each frame, so it knows the frame was drawn.
    if opened(ui, id) || s.browsers_changed_since_checked() {
        acts.push(Action::Run("assistant.checkBrowsers", json!({})));
    }
}

/// What's said of `target`: being checked, ready, or what's wrong and how to fix it, with
/// whether it's trouble. Nothing for what isn't a local browser, or before a check.
pub(crate) fn said(s: &Session, target: &BrowserTarget) -> Option<(String, bool)> {
    let name = match target {
        BrowserTarget::Cef => "CEF".to_owned(),
        BrowserTarget::AgentBrowser => "agent-browser".to_owned(),
        BrowserTarget::Endpoint(address) => address.to_string(),
        BrowserTarget::ChromeTab | BrowserTarget::Mcp(_) => return None,
    };
    if s.checking_browsers() {
        return Some((tf!("Checking {name}…", name = name), false));
    }
    let state = s.browser_readiness(target)?;
    let trouble = match (target, state) {
        (_, BrowserReadiness::Ready) => return Some((tf!("{name} is ready", name = name), false)),
        (BrowserTarget::Cef, _) => tl!("CEF isn't part of this installation. Reinstall MailCraft, or choose another browser.").to_owned(),
        (BrowserTarget::AgentBrowser, _) => tl!("MailCraft can't find agent-browser. Install it, or choose another browser.").to_owned(),
        (_, BrowserReadiness::NotABrowser) => {
            tf!("What answers at {address} isn't a browser's debugging endpoint. Check the address, or choose another browser.", address = name)
        }
        (_, BrowserReadiness::NotAnswering | BrowserReadiness::NotInstalled) => {
            tf!("Nothing answers at {address}. Start the browser with remote debugging on that port, or choose another browser.", address = name)
        }
    };
    Some((trouble, true))
}

/// What's said of `target`, on a line of its own: trouble with a warning before it.
pub(crate) fn show(s: &Session, t: &Tokens, ui: &mut Ui, target: &BrowserTarget) {
    if let Some((text, trouble)) = said(s, target) {
        line(t, ui, &text, trouble);
    }
}

/// `text` on a line of its own, small and dim, with a warning before it when it's trouble.
pub(crate) fn line(t: &Tokens, ui: &mut Ui, text: &str, trouble: bool) {
    ui.horizontal_wrapped(|ui| {
        if trouble {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, t.warn);
        }
        ui.label(RichText::new(text).small().color(t.dim));
    });
}
