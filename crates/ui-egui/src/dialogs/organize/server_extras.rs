//! What the rule editor shows of an Exchange rule beside its condition and action (gap 26): its
//! exception, where it sends mail on (each address in full, those outside the organisation said
//! so, as are names from the directory whose addresses it can't see), and that it does what
//! MailCraft doesn't show, which is kept as it is. Nothing is sent on anywhere the person didn't
//! type: the fields start as the rule has them, empty for a new one.

use mailcraft_engine::model::organize::{KEPT_REPLY, ServerExtras, ServerRule, outside, unseen_address};

use super::*;

/// Between the addresses of a field, as the editor shows them (a name from the directory can
/// hold a comma).
const BETWEEN: &str = "; ";

/// An Exchange rule's exception and forwards as the editor shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtrasForm {
    /// The exception the editor shows (`None`: none), and its text.
    pub except: Option<RuleTest>,
    pub except_text: String,
    pub forward_to: String,
    pub attached_to: String,
    pub redirect_to: String,
    /// As the rule had them when opened: what the editor doesn't show of them is kept.
    pub original: ServerExtras,
}

/// The tests an exception can be in the editor: those an Exchange rule looks at.
fn except_tests() -> Vec<RuleTest> {
    RuleTest::ALL.into_iter().filter(|x| x.on_server() && !x.needs_header()).collect()
}

/// The test the editor shows of an exception, and its text.
fn shown_except(c: &Condition) -> Option<(RuleTest, String)> {
    let (test, text, _) = conditions::first_shown(c)?;
    except_tests().contains(&test).then_some((test, text))
}

/// Addresses as the editor shows them, and back.
fn joined(list: &[String]) -> String {
    list.join(BETWEEN)
}

fn split(text: &str) -> Vec<String> {
    text.split(';').map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect()
}

impl ExtrasForm {
    pub fn of(x: &ServerExtras) -> ExtrasForm {
        let (except, except_text) = match x.except.as_slice() {
            [one] => shown_except(one).map_or((None, String::new()), |(t, text)| (Some(t), text)),
            _ => (None, String::new()),
        };
        ExtrasForm {
            except,
            except_text,
            forward_to: joined(&x.forward_to),
            attached_to: joined(&x.forward_attached_to),
            redirect_to: joined(&x.redirect_to),
            original: x.clone(),
        }
    }

    /// The rule's exceptions are more than the editor shows (several, or one it doesn't offer):
    /// they're said, and kept as they are.
    pub fn except_fixed(&self) -> bool {
        match self.original.except.as_slice() {
            [] => false,
            [one] => shown_except(one).is_none(),
            _ => true,
        }
    }

    /// Every address the rule sends mail on to, as typed.
    fn sends(&self) -> Vec<String> {
        [&self.forward_to, &self.attached_to, &self.redirect_to].iter().flat_map(|t| split(t)).collect()
    }

    /// The exceptions and forwards as the editor says them; why not, when a test or an address
    /// typed isn't one. An address the rule named stays as it was named (a person from the
    /// directory by their name); a new one is a whole address.
    pub fn to_extras(&self) -> Result<ServerExtras, String> {
        let except = match (self.except_fixed(), self.except) {
            (true, _) => self.original.except.clone(),
            (false, None) => Vec::new(),
            (false, Some(test)) => {
                if test.needs_text() && self.except_text.trim().is_empty() {
                    return Err(tl!("Say what to look for").to_string());
                }
                vec![test.condition(&self.except_text, "")?]
            }
        };
        let had = self.original.sends_to();
        for a in self.sends() {
            let named = had.iter().any(|h| h.trim() == a);
            let whole =
                a.split_once('@').is_some_and(|(u, d)| !u.is_empty() && d.contains('.') && !d.contains('@')) && !a.contains(char::is_whitespace);
            if !named && !whole {
                return Err(tf!("“{text}” isn't an address: give whole addresses, such as ana@example.com", text = a));
            }
        }
        Ok(ServerExtras {
            except,
            forward_to: split(&self.forward_to),
            forward_attached_to: split(&self.attached_to),
            redirect_to: split(&self.redirect_to),
            kept: self.original.kept.clone(),
            kept_conditions: self.original.kept_conditions,
        })
    }
}

/// The exception's rows: its test and text, or the exceptions in words when they're more than
/// the editor shows.
pub(super) fn except_rows(g: &mut crate::widgets::Rows<'_>, s: &Session, x: &mut ExtrasForm) {
    if x.except_fixed() {
        g.cell(|ui| ui.label(tl!("Except if")));
        let said = conditions::said(s, &Condition::Any { of: x.original.except.clone() });
        g.cell(|ui| ui.add(egui::Label::new(said).wrap()));
        g.end_row();
        return;
    }
    let l = g.cell(|ui| ui.label(tl!("Except if")));
    let mut choices: Vec<Option<RuleTest>> = vec![None];
    choices.extend(except_tests().into_iter().map(Some));
    let said = |c: Option<RuleTest>| c.map_or_else(|| tl!("No exception").to_string(), |t| t.label().to_string());
    g.cell(|ui| {
        let r = egui::ComboBox::from_id_salt("rule-except")
            .width(ui.available_width())
            .selected_text(said(x.except))
            .show_choices(ui, |ui| {
                for c in choices.iter().copied() {
                    ui.selectable_value(&mut x.except, c, said(c));
                }
            })
            .response
            .labelled_by(l.id);
        crate::drop_down::keys(ui, &r, &mut x.except, &choices);
    });
    g.end_row();
    if x.except.is_some_and(RuleTest::needs_text) {
        g.cell(|ui| ui.label(""));
        g.cell(|ui| ui.add(crate::widgets::line_edit(&mut x.except_text).hint_text(tl!("Text or address")).desired_width(ui.available_width())));
        g.end_row();
    }
}

/// Where the rule sends mail on: forwarded, and redirected; forwarded as an attachment when it
/// does that. Each address in full, as typed.
pub(super) fn send_rows(g: &mut crate::widgets::Rows<'_>, x: &mut ExtrasForm) {
    let attached = !x.original.forward_attached_to.is_empty() || !x.attached_to.trim().is_empty();
    let mut fields: Vec<(&str, &str, &mut String)> = vec![(tl!("Forward to"), "rule-forward", &mut x.forward_to)];
    if attached {
        fields.push((tl!("Forward as an attachment to"), "rule-attached", &mut x.attached_to));
    }
    fields.push((tl!("Redirect to"), "rule-redirect", &mut x.redirect_to));
    for (label, salt, text) in fields {
        let l = g.cell(|ui| ui.label(label));
        g.cell(|ui| {
            ui.push_id(salt, |ui| {
                ui.add(crate::widgets::line_edit(text).hint_text(tl!("Addresses, separated by ;")).desired_width(ui.available_width()))
                    .labelled_by(l.id)
            })
        });
        g.end_row();
    }
}

/// Under the form: the addresses outside the organisation mail goes to, the names from the
/// directory whose addresses MailCraft can't see (they may be outside it), and that the rule
/// does what MailCraft doesn't show.
pub(super) fn notes(ui: &mut Ui, t: &Tokens, x: &ExtrasForm, own: &str) {
    let out: Vec<String> = x.sends().into_iter().filter(|a| outside(a, own)).collect();
    if !out.is_empty() {
        let said = tf!("Mail goes outside your organisation, to: {addresses}", addresses = out.join(", "));
        ui.add(egui::Label::new(RichText::new(said).color(t.warn)).wrap());
    }
    let unseen: Vec<String> = x.sends().into_iter().filter(|a| unseen_address(a)).collect();
    if !unseen.is_empty() {
        let said = tf!(
            "MailCraft can't see the addresses of these names from your directory, so mail may go outside your organisation: {names}",
            names = unseen.join(", ")
        );
        ui.add(egui::Label::new(RichText::new(said).color(t.warn)).wrap());
    }
    if !x.original.kept.is_empty() {
        ui.add(
            egui::Label::new(RichText::new(tl!("This rule also does what MailCraft doesn't show: that's kept as it is.")).color(t.dim).small())
                .wrap(),
        );
    }
}

/// Whether a rule on the server runs on every message: it has no conditions at all (Outlook's
/// "apply to every message"), not merely none MailCraft shows.
pub(super) fn every_message(filter: &Condition, x: &ServerExtras) -> bool {
    filter.tests().is_empty() && !x.kept_conditions
}

/// What a rule on the server looks at, as "If it …" goes on: what MailCraft shows, else that
/// it looks at what MailCraft doesn't.
pub(super) fn condition_said(s: &Session, filter: &Condition) -> String {
    if filter.tests().is_empty() { tl!("matches what MailCraft doesn't show").to_string() } else { conditions::said(s, filter) }
}

/// A rule on the server in words: what it looks at (every message, when it has no conditions),
/// its exception, and all it does (where it sends mail on, each address in full).
pub(super) fn describe_server(s: &Session, r: &ServerRule, rule: &Rule) -> String {
    let x = &r.extras;
    let condition = condition_said(s, &rule.filter);
    let mut acts = action_words(s, rule);
    if !x.forward_to.is_empty() {
        acts.push(tf!("forward to {addresses}", addresses = x.forward_to.join(", ")));
    }
    if !x.forward_attached_to.is_empty() {
        acts.push(tf!("forward as an attachment to {addresses}", addresses = x.forward_attached_to.join(", ")));
    }
    if !x.redirect_to.is_empty() {
        acts.push(tf!("redirect to {addresses}", addresses = x.redirect_to.join(", ")));
    }
    if x.kept.iter().any(|k| k == KEPT_REPLY) {
        acts.push(tl!("reply with a saved message").to_string());
    }
    if x.kept.iter().any(|k| k != KEPT_REPLY) {
        acts.push(tl!("more that MailCraft doesn't show").to_string());
    }
    let action = acts.join(", ");
    let exception = conditions::said(s, &Condition::Any { of: x.except.clone() });
    match (every_message(&rule.filter, x), x.except.is_empty()) {
        (true, true) => tf!("For every message: {action}", action = action),
        (true, false) => tf!("For every message, except if it {exception}: {action}", exception = exception, action = action),
        (false, true) => tf!("If it {condition}: {action}", condition = condition, action = action),
        (false, false) => {
            tf!("If it {condition}, except if it {exception}: {action}", condition = condition, exception = exception, action = action)
        }
    }
}
