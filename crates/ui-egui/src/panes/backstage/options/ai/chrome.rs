//! AI settings › Always allowed › Chrome (owner decisions, 2026-12-20 and 21): what MailCraft's
//! AI may do with files in the person's Chrome, and whether it submits forms there, each allowed
//! on sites the chat approved (the owner's default), asked each time, or off; how sites are approved (per site, until the connection
//! ends or moves); and the sites the current connection holds, each with Forget. Only the
//! person changes them (the commands are theirs alone).

use super::*;
use mailcraft_engine::ChromeFiles;

pub(in crate::panes::backstage::options) fn chrome(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let about = tl!("What MailCraft's AI may do in your Chrome once a chat is connected to it");
    card(ui, t, tl!("Chrome"), Some(about), |ui| {
        let downloads = Files {
            cmd: "ai.chromeDownloads",
            label: tl!("Downloads in Chrome"),
            about: tl!("A file from a site into the chat, kept there as the chat's files are"),
            mode: s.prefs.ai.chrome_downloads,
        };
        files(s, t, ui, true, &downloads, acts);
        let uploads = Files {
            cmd: "ai.chromeUploads",
            label: tl!("Uploads in Chrome"),
            about: tl!("A file the chat holds, put into a site's file field or drop area"),
            mode: s.prefs.ai.chrome_uploads,
        };
        files(s, t, ui, false, &uploads, acts);
        let forms = Files {
            cmd: "ai.chromeForms",
            label: tl!("Submitting forms"),
            about: tl!("A form's submit button, or Enter in a form, on a site the chat approved. Passwords stay yours"),
            mode: s.prefs.ai.chrome_forms,
        };
        files(s, t, ui, false, &forms, acts);
        let approval =
            tl!("Per site: the first time a chat uses a site, you approve it. Approvals last until the connection ends or moves to another chat");
        setting(ui, t, false, tl!("Site approval"), Some(approval), |ui| {
            ui.label(RichText::new(tl!("Per site")).color(t.text));
        });
        connection(s, t, ui, acts);
    });
}

/// One of the settings: its command, its words and how it's set.
struct Files {
    cmd: &'static str,
    label: &'static str,
    about: &'static str,
    mode: ChromeFiles,
}

/// How a choice is named.
fn said(mode: ChromeFiles) -> &'static str {
    match mode {
        ChromeFiles::Approved => tl!("Allowed on approved sites"),
        ChromeFiles::Ask => tl!("Ask each time"),
        ChromeFiles::Off => tl!("Off"),
    }
}

/// A setting, picked from its three choices.
fn files(s: &Session, t: &Tokens, ui: &mut Ui, first: bool, f: &Files, acts: &mut Vec<Action>) {
    setting_by(s, f.cmd, ui, t, first, f.label, Some(f.about), |ui| {
        let mut chosen = f.mode;
        let picker = egui::ComboBox::from_id_salt(f.cmd).width(220.0).selected_text(said(f.mode)).show_choices(ui, |ui| {
            for mode in ChromeFiles::ALL {
                if ui.selectable_label(chosen == mode, said(mode)).clicked() {
                    chosen = mode;
                }
            }
        });
        let response = picker.response.accessible_name(f.label);
        crate::drop_down::keys(ui, &response, &mut chosen, &ChromeFiles::ALL);
        if chosen != f.mode {
            acts.push(Action::Run(f.cmd, json!({"mode": chosen.code()})));
        }
    });
}

/// The chats holding Chrome, each site approved in them with Forget.
fn connection(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let held = s.chrome_connections();
    if held.is_empty() {
        setting(ui, t, false, tl!("The current connection"), Some(tl!("Chrome isn't connected to a chat")), |_| {});
        return;
    }
    for (chat, title, sites) in held {
        let whose = tf!("Approved in “{chat}”", chat = title);
        if sites.is_empty() {
            setting(ui, t, false, tl!("The current connection"), Some(tl!("No site approved yet")), |_| {});
        }
        for site in sites {
            setting(ui, t, false, &site, Some(&whose), |ui| {
                if button(ui, &site, tl!("Forget"), true).clicked() {
                    acts.push(Action::Run("ai.chromeForgetSite", json!({"chat": chat, "site": site})));
                }
            });
        }
    }
}
