//! Dialogs: automatic replies with their look (gap 30). Exchange and JMAP servers keep a reply as
//! HTML (bold, links, a signature, as Outlook and Outlook on the web set it): it's edited in a
//! message editor of its own, as a template is, and saved back with its look.

use mailcraft_engine::mime::rich::{self, Styles};
use mailcraft_engine::model::job::Vacation;

use super::super::writing::signatures::SignatureEditor;
use super::*;

/// The editor id of the reply inside the organisation (each editor has its own, as the
/// signature's and a template's have).
pub(crate) const INSIDE_ID: u64 = crate::rich_edit::REPLY_INSIDE_ID;
/// The editor id of the reply outside it.
pub(crate) const OUTSIDE_ID: u64 = crate::rich_edit::REPLY_OUTSIDE_ID;

/// One reply in its editor, and what it was as read: unchanged, it's saved as the server has it.
#[derive(Clone, Debug)]
pub(crate) struct LookedReply {
    pub compose: Compose,
    pub(crate) editor: SignatureEditor,
    /// Its words as the server gave them (the text saved while nothing's changed, which the
    /// server knows its own reply by).
    was_text: String,
    /// Its text and look as the editor opened on them.
    loaded: (String, Styles),
}

impl LookedReply {
    /// `text`, with its look `html` when it has one.
    pub(crate) fn new(id: u64, text: &str, html: Option<&str>) -> LookedReply {
        let (body, styles, inline) = match html.filter(|h| !h.trim().is_empty()) {
            Some(h) => mailcraft_engine::mime::signature_html(h),
            None => (text.to_string(), Styles::plain(text), Vec::new()),
        };
        let loaded = (body.clone(), styles.clone());
        LookedReply {
            compose: Compose { id, body, styles, inline, ..Default::default() },
            editor: SignatureEditor(crate::rich_edit::Editor::new(id)),
            was_text: text.to_string(),
            loaded,
        }
    }

    fn changed(&self) -> bool {
        let mut styles = self.compose.styles.clone();
        styles.fit(&self.compose.body);
        let mut was = self.loaded.1.clone();
        was.fit(&self.loaded.0);
        self.compose.body != self.loaded.0 || styles != was
    }

    /// Its words, its pictures left out.
    pub(crate) fn words(&self) -> String {
        if !self.changed() {
            return self.was_text.clone();
        }
        self.compose.body.chars().filter(|c| *c != rich::PICTURE).collect::<String>().trim_end().to_string()
    }

    /// Its look as HTML to save: only when it changed and has (or had) one; else the words say
    /// it (unchanged, the server keeps its own).
    pub(crate) fn html(&self) -> Option<String> {
        if !self.changed() {
            return None;
        }
        let text = self.compose.body.trim_end();
        let mut styles = self.compose.styles.clone();
        styles.fit(text);
        // Plain before and after: the words alone, as a plain reply was always saved.
        let plain_now = styles.is_plain() && !text.contains(rich::PICTURE);
        let plain_was = self.loaded.1.is_plain() && !self.loaded.0.contains(rich::PICTURE);
        (!(plain_now && plain_was)).then(|| mailcraft_engine::mime::embed_pictures(&rich::to_html(text, &styles), &self.compose.inline))
    }

    /// The editor, with its formatting bar.
    pub(crate) fn draw(&mut self, ui: &mut Ui, t: &Tokens, salt: &str, acts: &mut Vec<Action>) {
        let LookedReply { compose, editor, .. } = self;
        crate::rich_edit::template_bar(ui, t, &mut editor.0, compose, acts);
        egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(salt).max_height(120.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_min_height(120.0);
                crate::rich_edit::body(ui, t, &mut editor.0, compose, None, acts);
                crate::rich_edit::link_dialog(ui, t, &mut editor.0, compose);
            });
        });
    }
}

/// The replies inside and outside the organisation, each in its editor.
#[derive(Clone, Debug)]
pub(crate) struct LookedReplies {
    pub inside: LookedReply,
    pub outside: LookedReply,
}

impl LookedReplies {
    pub(crate) fn of(v: &Vacation) -> Box<LookedReplies> {
        let external = v.external.as_deref().unwrap_or(&v.text);
        let external_html = if v.external.is_some() { v.external_html.as_deref() } else { v.html.as_deref() };
        Box::new(LookedReplies {
            inside: LookedReply::new(INSIDE_ID, &v.text, v.html.as_deref()),
            outside: LookedReply::new(OUTSIDE_ID, external, external_html),
        })
    }
}
