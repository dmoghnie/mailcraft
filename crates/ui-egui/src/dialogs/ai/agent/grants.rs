//! What an agent is granted, in its editor (design 5.1, 5.2): of what AI settings hold, which
//! folders it may save files into, which secrets its scripts may use, which MCP servers it may
//! call, and whether it may use the web. A grant never widens a setting, so only what the
//! settings hold is offered; a kind they hold none of isn't shown.

use super::*;

pub(super) fn draw(ui: &mut Ui, f: &mut AgentForm, s: &Session, t: &Tokens) {
    let ai = &s.prefs.ai;
    let folders: Vec<(String, String)> = ai.save_folders.iter().map(|x| (x.id.clone(), x.name())).collect();
    let secrets: Vec<(String, String)> = ai.secrets.iter().map(|k| (k.name.clone(), k.name.clone())).collect();
    let servers: Vec<(String, String)> = ai.mcp.iter().map(|m| (m.name.clone(), m.name.clone())).collect();
    let web = ai.web_search.is_some() || ai.web_fetch || ai.script_web_enabled;
    let mut first = true;
    let mut kind = |ui: &mut Ui, label: &str| {
        if !std::mem::take(&mut first) {
            ui.add_space(crate::sizes::GAP_M);
        }
        label_over(ui, t, label);
    };
    if !folders.is_empty() {
        kind(ui, "Folders it may save files into");
        ticks(ui, &mut f.folders, &folders, tl!("Every folder, also those added later"));
    }
    if !secrets.is_empty() {
        kind(ui, "Secrets its scripts may use");
        ticks(ui, &mut f.secrets, &secrets, tl!("Every secret, also those added later"));
    }
    if !servers.is_empty() {
        kind(ui, "MCP servers it may call");
        ticks(ui, &mut f.mcp, &servers, tl!("Every server, also those added later"));
    }
    if web {
        kind(ui, "The web");
        ui.horizontal(|ui| {
            widgets::switch(ui, t, &mut f.web, tl!("The web"));
            ui.label(RichText::new(tl!("Searching, reading pages and its scripts' requests")).color(t.dim).small());
        });
    }
    if folders.is_empty() && secrets.is_empty() && servers.is_empty() && !web {
        note(ui, t, tl!("AI settings hold nothing to grant yet: folders to save into, secrets, MCP servers and the web are added there"));
    }
    ui.add_space(crate::sizes::GAP_M);
    note(ui, t, tl!("Always asked: sending, deleting, rules, settings, and anything a run started by arriving mail would change"));
}
