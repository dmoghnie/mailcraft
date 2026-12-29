//! The rule editor (Home › Rules › New rule, Edit): one condition and one action of a rule,
//! MailCraft's own or one on an account's server; what it doesn't show of a rule kept as it is.

use super::*;

/// The rule editor: what it shows, and what Save does. Whether it stays open.
pub(super) fn draw(ui: &mut Ui, f: &mut RuleForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, if f.index.is_some() { "Edit rule" } else { "New rule" });
    crate::widgets::Grid::new("rule").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |g| {
        g.cell(|ui| ui.label(tl!("Name")));
        g.cell(|ui| ui.add(crate::widgets::line_edit(&mut f.name).desired_width(ui.available_width())));
        g.end_row();
        // Mail arriving, or mail sent (issue #202): a rule on a server is for arriving mail.
        if f.server.is_none() {
            let l = g.cell(|ui| ui.label(tl!("Applies to")));
            let kinds = [false, true];
            let said = |sent: bool| if sent { tl!("Mail you send") } else { tl!("Mail that arrives") };
            g.cell(|ui| {
                let r = egui::ComboBox::from_id_salt("rule-sent")
                    .width(ui.available_width())
                    .selected_text(said(f.sent))
                    .show_choices(ui, |ui| {
                        for k in kinds {
                            ui.selectable_value(&mut f.sent, k, said(k));
                        }
                    })
                    .response
                    .labelled_by(l.id);
                crate::drop_down::keys(ui, &r, &mut f.sent, &kinds);
            });
            g.end_row();
            // The feeds send none.
            if f.sent && f.scope.as_deref().is_some_and(mailcraft_engine::is_feeds_id) {
                f.scope = None;
            }
            // Mail sent isn't list mail.
            if f.sent && !f.test.for_sent() {
                f.test = RuleTest::To;
            }
        }
        // (The news feeds' own rules: for items arriving, never for mail sent.)
        let feeds = s.feeds_account().filter(|_| !f.sent).map(str::to_string);
        if f.server.is_none() && (s.mail_accounts().count() > 1 || feeds.is_some()) {
            let l = g.cell(|ui| ui.label(tl!("For mail to")));
            let mut scopes: Vec<Option<String>> = vec![None];
            scopes.extend(s.mail_accounts().map(|a| Some(a.config.id.clone())));
            scopes.extend(feeds.clone().map(Some));
            let said = |x: &Option<String>| match x {
                None => tl!("Every account").to_string(),
                // (With none followed now, it's for those followed next.)
                Some(id) if mailcraft_engine::is_feeds_id(id) => tl!("RSS feeds").to_string(),
                Some(id) => s.account(id).map_or_else(|| id.clone(), |a| a.config.email.clone()),
            };
            g.cell(|ui| {
                let r = egui::ComboBox::from_id_salt("rule-scope")
                    .width(ui.available_width())
                    .selected_text(said(&f.scope))
                    .show_choices(ui, |ui| {
                        for x in &scopes {
                            ui.selectable_value(&mut f.scope, x.clone(), said(x));
                        }
                    })
                    .response
                    .labelled_by(l.id);
                crate::drop_down::keys(ui, &r, &mut f.scope, &scopes);
            });
            g.end_row();
        }
        // What an item of a feed has to look at, and what can be done with one.
        let for_feeds = f.scope.as_deref().is_some_and(mailcraft_engine::is_feeds_id);
        let named_a_feed = f.test == RuleTest::Feed;
        if for_feeds && !f.test.for_feeds() || !for_feeds && f.test == RuleTest::Feed {
            f.test = RuleTest::Subject;
        }
        if for_feeds && !f.action.for_feeds() {
            f.action = RuleDo::MarkRead;
            f.target.clear();
        }
        // What the server can run: Exchange's rules say less than MailCraft's; Sieve's
        // say what MailCraft's do (issue #243).
        let exchange = exchange_target(f, s);
        // Conditions combined in ways the editor can't show are said, and kept as they are.
        if let Some(r) = f.original.as_ref().filter(|_| f.conditions_fixed()) {
            g.cell(|ui| ui.label(tl!("Condition")));
            // An Exchange rule with no conditions, or whose conditions are all ones MailCraft
            // doesn't show (gap 26).
            let said = match &f.extras {
                Some(x) if server_extras::every_message(&r.filter, &x.original) => tl!("Every message").to_string(),
                _ => server_extras::condition_said(s, &r.filter),
            };
            g.cell(|ui| ui.add(egui::Label::new(said).wrap()));
            g.end_row();
        } else {
            let l = g.cell(|ui| ui.label(tl!("Condition")));
            let tests: Vec<RuleTest> = RuleTest::ALL
                .into_iter()
                .filter(|x| (!exchange || x.on_server()) && (exchange || !x.exchange_only()) && (!f.sent || x.for_sent()))
                .filter(|x| if for_feeds { x.for_feeds() } else { *x != RuleTest::Feed })
                .collect();
            g.cell(|ui| {
                let r = egui::ComboBox::from_id_salt("rule-test")
                    .width(ui.available_width())
                    .selected_text(f.test.label())
                    .show_choices(ui, |ui| {
                        for x in tests.iter().copied() {
                            ui.selectable_value(&mut f.test, x, x.label());
                        }
                    })
                    .response
                    .labelled_by(l.id);
                crate::drop_down::keys(ui, &r, &mut f.test, &tests);
            });
            g.end_row();
            // The feed's id isn't words to look for.
            if named_a_feed && f.test != RuleTest::Feed {
                f.text.clear();
            }
            if f.test.needs_header() {
                g.cell(|ui| ui.label(""));
                g.cell(|ui| {
                    let hint = tl!("Header name, such as X-Mailer");
                    ui.add(crate::widgets::line_edit(&mut f.header).hint_text(hint).desired_width(ui.available_width()))
                });
                g.end_row();
            }
            if f.test.needs_text() {
                g.cell(|ui| ui.label(""));
                g.cell(|ui| ui.add(crate::widgets::line_edit(&mut f.text).hint_text(tl!("Text or address")).desired_width(ui.available_width())));
                g.end_row();
            }
            // The feed, by its id: a word looked for isn't one, nor the other way about.
            if f.test == RuleTest::Feed {
                let ids: Vec<String> = s.feeds().iter().map(|x| x.id.clone()).collect();
                let was = f.original.as_ref().map(shown).filter(|((test, ..), ..)| *test == RuleTest::Feed).map(|((_, id, _), ..)| id);
                if !ids.contains(&f.text) && was.as_ref() != Some(&f.text) {
                    f.text = was.or_else(|| ids.first().cloned()).unwrap_or_default();
                }
                g.cell(|ui| ui.label(""));
                g.cell(|ui| {
                    let r = egui::ComboBox::from_id_salt("rule-feed")
                        .width(ui.available_width())
                        .selected_text(super::feed_label(s, &f.text))
                        .show_choices(ui, |ui| {
                            for x in &ids {
                                ui.selectable_value(&mut f.text, x.clone(), super::feed_label(s, x));
                            }
                        })
                        .response
                        .labelled_by(l.id);
                    crate::drop_down::keys(ui, &r, &mut f.text, &ids);
                });
                g.end_row();
            }
        }
        if exchange && let Some(x) = f.extras.as_mut() {
            server_extras::except_rows(g, s, x);
        }
        let l = g.cell(|ui| ui.label(tl!("Action")));
        let actions: Vec<RuleDo> = RuleDo::ALL
            .into_iter()
            .filter(|x| (!exchange || x.on_server()) && (exchange || !x.exchange_only()) && (!for_feeds || x.for_feeds()))
            .collect();
        g.cell(|ui| {
            let r = egui::ComboBox::from_id_salt("rule-do")
                .width(ui.available_width())
                .selected_text(f.action.label())
                .show_choices(ui, |ui| {
                    for x in actions.iter().copied() {
                        if ui.selectable_value(&mut f.action, x, x.label()).changed() {
                            f.target.clear();
                        }
                    }
                })
                .response
                .labelled_by(l.id);
            let was = f.action;
            crate::drop_down::keys(ui, &r, &mut f.action, &actions);
            if f.action != was {
                f.target.clear();
            }
        });
        g.end_row();
        match f.action {
            RuleDo::MoveTo | RuleDo::CopyTo => {
                let l = g.cell(|ui| ui.label(tl!("Folder")));
                let shown = f
                    .account
                    .as_deref()
                    .and_then(|a| s.folder(a, &f.target))
                    .map(|x| format!("{} ({})", crate::i18n::folder(x), s.account(&x.account).map(|a| a.shown_name()).unwrap_or_default()))
                    .unwrap_or_else(|| tl!("Choose…").into());
                // A rule on a server moves (or copies) mail to that mailbox's folders alone.
                let server = f.server.as_ref().map(|x| x.account.clone());
                let accounts: Vec<_> = s.mail_accounts().filter(|a| server.as_ref().is_none_or(|x| *x == a.config.id)).collect();
                g.cell(|ui| {
                    let r = egui::ComboBox::from_id_salt("rule-folder")
                        .width(ui.available_width())
                        .selected_text(shown)
                        .show_choices(ui, |ui| {
                            for a in &accounts {
                                ui.label(RichText::new(a.shown_name()).small().color(t.faint));
                                for x in a.folders.iter().filter(|x| x.selectable) {
                                    let on = f.account.as_deref() == Some(a.config.id.as_str()) && f.target == x.path;
                                    if ui.selectable_label(on, format!("{}{}", "    ".repeat(x.depth()), crate::i18n::folder(x))).clicked() {
                                        f.account = Some(a.config.id.clone());
                                        f.target = x.path.clone();
                                    }
                                }
                            }
                        })
                        .response
                        .labelled_by(l.id);
                    let folders: Vec<(Option<String>, String)> = accounts
                        .iter()
                        .flat_map(|a| a.folders.iter().filter(|x| x.selectable).map(|x| (Some(a.config.id.clone()), x.path.clone())))
                        .collect();
                    let mut at = (f.account.clone(), f.target.clone());
                    crate::drop_down::keys(ui, &r, &mut at, &folders);
                    (f.account, f.target) = at;
                });
                g.end_row();
            }
            RuleDo::Categorize => {
                let l = g.cell(|ui| ui.label(tl!("Category")));
                let shown = if f.target.is_empty() { tl!("Choose…").to_string() } else { tl!(&f.target).to_string() };
                g.cell(|ui| {
                    let r = egui::ComboBox::from_id_salt("rule-cat")
                        .width(ui.available_width())
                        .selected_text(shown)
                        .show_choices(ui, |ui| {
                            for c in &s.prefs.categories {
                                ui.selectable_value(&mut f.target, c.name.clone(), &c.name);
                            }
                        })
                        .response
                        .labelled_by(l.id);
                    let names: Vec<String> = s.prefs.categories.iter().map(|c| c.name.clone()).collect();
                    crate::drop_down::keys(ui, &r, &mut f.target, &names);
                });
                g.end_row();
            }
            _ => {}
        }
        if exchange && let Some(x) = f.extras.as_mut() {
            server_extras::send_rows(g, x);
        }
    });
    if exchange_target(f, s)
        && let Some(x) = &f.extras
    {
        let own = f.server.as_ref().and_then(|t| s.account(&t.account)).map(|a| a.config.email.clone()).unwrap_or_default();
        server_extras::notes(ui, t, x, &own);
    }
    ui.checkbox(&mut f.stop, tl!("Don't run later rules on mail this one matches"));
    if f.server.is_none() {
        let now = if f.sent {
            tl!("Run it now on the mail already in Sent")
        } else if f.scope.is_some() && f.scope.as_deref() == s.feeds_account() {
            tl!("Run it now on the items already here")
        } else {
            tl!("Run it now on the mail already in the Inbox")
        };
        ui.checkbox(&mut f.run_now, now);
    }
    if let Some(e) = &f.error {
        field_error(ui, t, e);
    }
    let (ok, cancel) = buttons(ui, t, "Save", true);
    if ok {
        // An Exchange rule's exception and forwards, as the editor says them (gap 26).
        let extras = f.extras.as_ref().filter(|_| exchange_target(f, s)).map(ExtrasForm::to_extras).transpose();
        match (f.to_rule().and_then(|r| extras.map(|x| (r, x))).and_then(|(r, x)| Ok((r, x, f.place_in(&s.rules)?))), &f.server) {
            // A rule on the server: saved there (it's shown as the server has it).
            (Ok((rule, extras, _)), Some(x)) => {
                if rule.actions.is_empty() && extras.as_ref().is_none_or(|e| e.sends_to().is_empty() && e.kept.is_empty()) {
                    f.error = Some(tl!("Choose an action, or where to send mail on").to_string());
                } else {
                    f.error = None;
                    let p = json!({"account": x.account, "id": x.id, "rule": rule, "extras": extras, "dropOutlookList": x.drop_outlook_list});
                    acts.push(Action::Submit("rules.serverSave", p));
                }
            }
            (Ok((rule, _, place)), None) => {
                let mut rules = s.rules.clone();
                let at = match place {
                    Some(i) => {
                        let enabled = rules.get(i).is_none_or(|r| r.enabled);
                        if let Some(slot) = rules.get_mut(i) {
                            *slot = Rule { enabled, ..rule };
                        }
                        i
                    }
                    None => {
                        rules.push(rule);
                        rules.len() - 1
                    }
                };
                f.error = None;
                // Run once it's saved, and only then (`runNow`, read where the save is
                // answered): run whatever came of the save, a save refused left the rule
                // as it was before, and that one ran over the Inbox.
                let run = if f.run_now { json!(at) } else { serde_json::Value::Null };
                acts.push(Action::Submit("rules.set", json!({"rules": rules, "runNow": run})));
            }
            (Err(e), _) => f.error = Some(e),
        }
    }
    !cancel
}

/// Whether the rule being edited is on an Exchange account's server (EWS or Microsoft Graph):
/// one that has exceptions and sends mail on, and looks at more than a Sieve one.
fn exchange_target(f: &RuleForm, s: &Session) -> bool {
    f.server.as_ref().and_then(|t| s.account(&t.account)).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some())
}

/// What the rule editor offers: one test and one action (rules made elsewhere can have more).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleTest {
    From,
    To,
    Subject,
    AnyText,
    HasAttachment,
    Bulk,
    ListId,
    /// A header by its name (gap 24): its value contains or is the text, or it's there at all.
    HeaderContains,
    HeaderIs,
    HeaderExists,
    /// The message's text, its importance, its size in KB: offered for Exchange's rules on the
    /// server (gap 26), which look at all of its text.
    Body,
    HighImportance,
    LowImportance,
    Larger,
    Smaller,
    /// One of a news feed's items: its text is the feed's id (issue #543).
    Feed,
    /// Any message: a rule without a condition to fill in (issue #494).
    Every,
}

impl RuleTest {
    pub(crate) const ALL: [RuleTest; 17] = [
        RuleTest::Feed,
        RuleTest::From,
        RuleTest::To,
        RuleTest::Subject,
        RuleTest::Body,
        RuleTest::AnyText,
        RuleTest::HasAttachment,
        RuleTest::HighImportance,
        RuleTest::LowImportance,
        RuleTest::Larger,
        RuleTest::Smaller,
        RuleTest::Bulk,
        RuleTest::ListId,
        RuleTest::HeaderContains,
        RuleTest::HeaderIs,
        RuleTest::HeaderExists,
        RuleTest::Every,
    ];
    pub(crate) fn label(self) -> &'static str {
        tl!(match self {
            RuleTest::From => "From contains",
            RuleTest::To => "To or Cc contains",
            RuleTest::Subject => "Subject contains",
            RuleTest::AnyText => "Sender, recipients or subject contain",
            RuleTest::HasAttachment => "Has attachments",
            RuleTest::Bulk => "Is a newsletter or list mail",
            RuleTest::ListId => "Mailing list (List-Id) contains",
            RuleTest::HeaderContains => "Header contains",
            RuleTest::HeaderIs => "Header is",
            RuleTest::HeaderExists => "Has the header",
            RuleTest::Body => "Message text contains",
            RuleTest::HighImportance => "Is of high importance",
            RuleTest::LowImportance => "Is of low importance",
            RuleTest::Larger => "Larger than (KB)",
            RuleTest::Smaller => "Smaller than (KB)",
            RuleTest::Feed => "Is from the feed",
            RuleTest::Every => "Every message",
        })
    }
    pub(crate) fn needs_text(self) -> bool {
        !matches!(
            self,
            RuleTest::HasAttachment
                | RuleTest::Bulk
                | RuleTest::HeaderExists
                | RuleTest::HighImportance
                | RuleTest::LowImportance
                | RuleTest::Feed
                | RuleTest::Every
        )
    }
    /// Whether it's offered for Exchange's rules on the server alone (gap 26): MailCraft's own
    /// rules see only the start of a message's text.
    pub(crate) fn exchange_only(self) -> bool {
        matches!(self, RuleTest::Body | RuleTest::HighImportance | RuleTest::LowImportance | RuleTest::Larger | RuleTest::Smaller)
    }
    /// The test it is, of `text` (a size's KB) and `header` (a header's name).
    pub(crate) fn condition(self, text: &str, header: &str) -> Result<Condition, String> {
        let t = text.trim().to_string();
        let header = header.to_string();
        let kb = || t.parse::<u32>().map_err(|_| tl!("Give the size in KB, as a whole number").to_string());
        Ok(match self {
            RuleTest::From => Condition::From { value: t, op: TextOp::Contains },
            RuleTest::To => Condition::To { value: t, op: TextOp::Contains },
            RuleTest::Subject => Condition::Subject { value: t, op: TextOp::Contains },
            RuleTest::AnyText => Condition::AnyText { value: t, op: TextOp::Contains },
            RuleTest::HasAttachment => Condition::HasAttachment,
            RuleTest::Bulk => Condition::Bulk,
            RuleTest::ListId => Condition::ListId { value: t, op: TextOp::Contains },
            RuleTest::HeaderContains => Condition::Header { name: header, value: t, op: TextOp::Contains },
            RuleTest::HeaderIs => Condition::Header { name: header, value: t, op: TextOp::Is },
            RuleTest::HeaderExists => Condition::HeaderExists { name: header },
            RuleTest::Body => Condition::Preview { value: t, op: TextOp::Contains },
            RuleTest::HighImportance => Condition::Importance { value: mailcraft_engine::model::organize::Importance::High },
            RuleTest::LowImportance => Condition::Importance { value: mailcraft_engine::model::organize::Importance::Low },
            RuleTest::Larger => Condition::Larger { kb: kb()? },
            RuleTest::Smaller => Condition::Smaller { kb: kb()? },
            RuleTest::Feed => Condition::Feed { value: t },
            RuleTest::Every => Condition::Every,
        })
    }
    /// Whether it names a header (`RuleForm::header`).
    pub(crate) fn needs_header(self) -> bool {
        matches!(self, RuleTest::HeaderContains | RuleTest::HeaderIs | RuleTest::HeaderExists)
    }
    /// Whether a rule on an Exchange server can look at it (issue #139): not a header by its
    /// name, nor a list's.
    pub(crate) fn on_server(self) -> bool {
        !matches!(self, RuleTest::AnyText | RuleTest::Bulk | RuleTest::ListId | RuleTest::Feed | RuleTest::Every) && !self.needs_header()
    }
    /// Whether it says anything of a news feed's item, which is to nobody and has no files
    /// attached (issue #543).
    pub(crate) fn for_feeds(self) -> bool {
        matches!(self, RuleTest::Feed | RuleTest::From | RuleTest::Subject | RuleTest::Every)
    }
    /// Whether it says anything of mail the user sends (issue #202).
    pub(crate) fn for_sent(self) -> bool {
        !matches!(self, RuleTest::Bulk | RuleTest::ListId | RuleTest::Feed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleDo {
    MoveTo,
    CopyTo,
    Archive,
    Delete,
    Categorize,
    MarkRead,
    Flag,
    Pin,
    /// Nothing but what's beside: an Exchange rule that only sends mail on (gap 26).
    Nothing,
}

impl RuleDo {
    /// Whether a rule on an Exchange server can do it (issue #139).
    pub(crate) fn on_server(self) -> bool {
        !matches!(self, RuleDo::CopyTo | RuleDo::Flag | RuleDo::Pin)
    }
    /// Whether it's offered for Exchange's rules on the server alone (gap 26).
    pub(crate) fn exchange_only(self) -> bool {
        self == RuleDo::Nothing
    }
    /// Whether it can be done with a news feed's item, which stays in its feed's folder or goes to
    /// Deleted Items (issue #543).
    pub(crate) fn for_feeds(self) -> bool {
        !matches!(self, RuleDo::MoveTo | RuleDo::CopyTo | RuleDo::Archive)
    }
    pub(crate) const ALL: [RuleDo; 9] = [
        RuleDo::MoveTo,
        RuleDo::CopyTo,
        RuleDo::Archive,
        RuleDo::Delete,
        RuleDo::Categorize,
        RuleDo::MarkRead,
        RuleDo::Flag,
        RuleDo::Pin,
        RuleDo::Nothing,
    ];
    pub(crate) fn label(self) -> &'static str {
        tl!(match self {
            RuleDo::MoveTo => "Move to folder",
            RuleDo::CopyTo => "Copy to folder",
            RuleDo::Archive => "Archive",
            RuleDo::Delete => "Delete",
            RuleDo::Categorize => "Categorize",
            RuleDo::MarkRead => "Mark as read",
            RuleDo::Flag => "Flag",
            RuleDo::Pin => "Pin",
            RuleDo::Nothing => "No other action",
        })
    }
}

#[derive(Clone, Debug)]
pub struct RuleForm {
    /// The rule being changed (`None`: a new one).
    pub index: Option<usize>,
    pub name: String,
    pub test: RuleTest,
    pub text: String,
    /// The header's name, for a test of one (`RuleTest::needs_header`).
    pub header: String,
    pub action: RuleDo,
    /// A folder path (`MoveTo`, `CopyTo`) or a category name (`Categorize`).
    pub target: String,
    /// The account `target`'s folder is in (`MoveTo`, `CopyTo`).
    pub account: Option<String>,
    /// The account whose mail the rule is for (`None`: every account's). Apart from the move's
    /// folder's: a rule moves mail into another account's folder too, as Outlook's can (it
    /// became the rule's account, and the mail it was meant for never matched).
    pub scope: Option<String>,
    pub stop: bool,
    /// Run it on the mail already in the Inbox (or Sent) once saved (Outlook's "run this rule
    /// now").
    pub run_now: bool,
    /// On mail the user sends, not mail arriving (issue #202).
    pub sent: bool,
    pub error: Option<String>,
    /// The rule as it was when opened: what the editor doesn't show of it (more conditions or
    /// actions, "any" of them, the account it's for) is kept, and of what it shows only what was
    /// changed goes in.
    pub original: Option<Rule>,
    /// A rule on an Exchange account's server (issue #139); `None`: MailCraft's own.
    pub server: Option<ServerTarget>,
    /// A rule on the server's exception and forwards (gap 26): shown and saved for an
    /// Exchange account's.
    pub extras: Option<ExtrasForm>,
}

/// The texts of a rule that looks for any of several of one kind (a rule made in Outlook from
/// several people, or with several words, issue #214), and that kind.
fn any_of(r: &Rule) -> Option<(RuleTest, Vec<&str>)> {
    let Condition::Any { of } = &r.filter else { return None };
    if of.len() < 2 {
        return None;
    }
    let mut test = None;
    let mut texts = Vec::new();
    for c in of {
        let (kind, text) = match c {
            Condition::From { value, op: TextOp::Contains } => (RuleTest::From, value),
            Condition::To { value, op: TextOp::Contains } => (RuleTest::To, value),
            Condition::Subject { value, op: TextOp::Contains } => (RuleTest::Subject, value),
            Condition::AnyText { value, op: TextOp::Contains } => (RuleTest::AnyText, value),
            Condition::ListId { value, op: TextOp::Contains } => (RuleTest::ListId, value),
            // Outlook's "with specific words in the body" (gap 26).
            Condition::Preview { value, op: TextOp::Contains } => (RuleTest::Body, value),
            _ => return None,
        };
        if *test.get_or_insert(kind) != kind {
            return None;
        }
        texts.push(text.as_str());
    }
    Some((test?, texts))
}

/// Between the texts of a rule that looks for any of several, as the editor shows them.
const ANY_OF: &str = "; ";

/// What the editor shows of a rule: its first condition (all its texts, separated by ";", when
/// it looks for any of several of one kind; the header's name, for one of a header) and its
/// first action. Conditions it can't show stand as list mail, left as they are
/// (`conditions_fixed`).
fn shown(r: &Rule) -> (conditions::Shown, RuleDo, String) {
    let test = match any_of(r) {
        Some((test, texts)) => (test, texts.join(ANY_OF), String::new()),
        None => conditions::first_shown(&r.filter).unwrap_or((RuleTest::Bulk, String::new(), String::new())),
    };
    let (action, target) = match r.actions.first() {
        Some(RuleAction::MoveTo(f)) | Some(RuleAction::MoveToAccount { folder: f, .. }) => (RuleDo::MoveTo, f.clone()),
        Some(RuleAction::CopyTo { folder, .. }) => (RuleDo::CopyTo, folder.clone()),
        Some(RuleAction::MoveToRole(FolderRole::Trash)) | Some(RuleAction::Delete) => (RuleDo::Delete, String::new()),
        Some(RuleAction::MoveToRole(_)) => (RuleDo::Archive, String::new()),
        Some(RuleAction::Categorize(c)) => (RuleDo::Categorize, c.clone()),
        Some(RuleAction::MarkRead) => (RuleDo::MarkRead, String::new()),
        Some(RuleAction::Flag) => (RuleDo::Flag, String::new()),
        Some(RuleAction::Pin) => (RuleDo::Pin, String::new()),
        None => (RuleDo::Nothing, String::new()),
    };
    (test, action, target)
}

/// The account the folder of `r`'s move or copy is in: the one it names, else the rule's own.
fn folder_account(r: &Rule) -> Option<String> {
    match r.actions.first() {
        Some(RuleAction::MoveToAccount { account, .. } | RuleAction::CopyTo { account: Some(account), .. }) => Some(account.clone()),
        _ => r.account.clone(),
    }
}

/// A move into `path` of `folder_account`, for a rule for `scope`'s mail: named by its account
/// when that isn't the rule's own.
fn move_action(scope: Option<&str>, folder_account: Option<&str>, path: &str) -> RuleAction {
    match folder_account {
        Some(a) if scope != Some(a) => RuleAction::MoveToAccount { account: a.to_string(), folder: path.to_string() },
        _ => RuleAction::MoveTo(path.to_string()),
    }
}

/// `new` in the place of a list's first, or as its only one.
pub(super) fn put_first<T>(list: &mut Vec<T>, new: T) {
    match list.first_mut() {
        Some(first) => *first = new,
        None => list.push(new),
    }
}

impl RuleForm {
    /// The rule being changed has conditions the editor can't show (combined with any or not,
    /// nested, or comparing other than by what a text contains; the text, importance or size
    /// but in a rule on a server, gap 26): they're kept as they are.
    pub(crate) fn conditions_fixed(&self) -> bool {
        let offered = |t: RuleTest| !t.exchange_only() || self.extras.is_some();
        let shown = |r: &Rule| conditions::first_shown(&r.filter).is_some_and(|(t, ..)| offered(t));
        self.original.as_ref().is_some_and(|r| !any_of(r).is_some_and(|(t, _)| offered(t)) && !shown(r))
    }

    pub(crate) fn to_rule(&self) -> Result<Rule, String> {
        if self.name.trim().is_empty() {
            return Err(tl!("Give the rule a name").to_string());
        }
        if !self.conditions_fixed() && self.test.needs_text() && self.text.trim().is_empty() {
            return Err(tl!("Say what to look for").to_string());
        }
        let header = self.header.trim().to_string();
        if !self.conditions_fixed() && self.test.needs_header() && !mailcraft_engine::model::organize::header_name_ok(&header) {
            return Err(tl!("Give the header's name, without spaces or a colon, such as X-Mailer").to_string());
        }
        let make = |t: &str| self.test.condition(t, &header);
        let condition = || make(&self.text);
        let action = match self.action {
            RuleDo::MoveTo | RuleDo::CopyTo if self.target.is_empty() => return Err(tl!("Pick a folder").to_string()),
            RuleDo::MoveTo => move_action(self.scope.as_deref(), self.account.as_deref(), &self.target),
            // Named by its account when that isn't the rule's own, as a move.
            RuleDo::CopyTo => {
                RuleAction::CopyTo { account: self.account.clone().filter(|a| self.scope.as_ref() != Some(a)), folder: self.target.clone() }
            }
            RuleDo::Archive => RuleAction::MoveToRole(FolderRole::Archive),
            RuleDo::Delete => RuleAction::Delete,
            RuleDo::Categorize if self.target.is_empty() => return Err(tl!("Pick a category").to_string()),
            RuleDo::Categorize => RuleAction::Categorize(self.target.clone()),
            RuleDo::MarkRead => RuleAction::MarkRead,
            RuleDo::Flag => RuleAction::Flag,
            RuleDo::Pin => RuleAction::Pin,
            RuleDo::Nothing => return self.without_action(),
        };
        let Some(original) = &self.original else {
            return Ok(Rule {
                name: self.name.trim().to_string(),
                enabled: true,
                account: self.scope.clone(),
                filter: Condition::all(vec![condition()?]),
                actions: vec![action],
                stop: self.stop,
                sent: self.sent,
            });
        };
        let ((test, text, was_header), act, target) = shown(original);
        let mut rule = Rule { name: self.name.trim().to_string(), stop: self.stop, sent: self.sent, account: self.scope.clone(), ..original.clone() };
        if !self.conditions_fixed() && (self.test != test || self.text.trim() != text.trim() || header != was_header.trim()) {
            match any_of(original) {
                // Any of several (issue #214): each the box holds, separated by ";".
                Some(_) if self.test.needs_text() => {
                    let each: Vec<Condition> = self.text.split(';').filter(|t| !t.trim().is_empty()).map(make).collect::<Result<_, _>>()?;
                    if each.is_empty() {
                        return Err(tl!("Say what to look for").to_string());
                    }
                    rule.filter = Condition::Any { of: each };
                }
                Some(_) => rule.filter = Condition::all(vec![condition()?]),
                None => conditions::put_first_test(&mut rule.filter, condition()?),
            }
        }
        // A move named again when its folder, or whose mail the rule is for, changed (a folder of
        // the rule's own account is named without it).
        let moved_elsewhere =
            matches!(self.action, RuleDo::MoveTo | RuleDo::CopyTo) && (self.account != folder_account(original) || self.scope != original.account);
        if self.action != act || self.target != target || moved_elsewhere {
            put_first(&mut rule.actions, action);
        }
        Ok(rule)
    }

    /// The rule as [`RuleForm::to_rule`] makes it, without the action the editor shows (an
    /// Exchange rule that only sends mail on, gap 26): made with one in that action's place,
    /// the first, which is then left out; the rest of what it did stays.
    fn without_action(&self) -> Result<Rule, String> {
        let mut rule = RuleForm { action: RuleDo::MarkRead, ..self.clone() }.to_rule()?;
        rule.actions = rule.actions.into_iter().skip(1).collect();
        Ok(rule)
    }

    /// Where the rule being edited is in `rules` now: at its place, or wherever it went to (on
    /// or off by now). Never another put in its place meanwhile, which Save wrote over (found
    /// in GHSA-j6hp-9m89-5m2c's twenty-eighth review). `None`: a new one.
    /// One on the server has none here: it's told by its id there (found in the twenty-ninth
    /// review: looked for here too, no change to one could be saved).
    fn place_in(&self, rules: &[Rule]) -> Result<Option<usize>, String> {
        if self.server.is_some() {
            return Ok(None);
        }
        let (Some(at), Some(was)) = (self.index, &self.original) else { return Ok(None) };
        let same = |r: &Rule| Rule { enabled: was.enabled, ..r.clone() } == *was;
        if rules.get(at).is_some_and(same) {
            return Ok(Some(at));
        }
        match rules.iter().position(same) {
            Some(at) => Ok(Some(at)),
            None => Err(tl!("This rule changed after you opened it: open it again").to_string()),
        }
    }

    pub(crate) fn from_rule(index: usize, r: &Rule) -> RuleForm {
        let ((test, text, header), action, target) = shown(r);
        RuleForm {
            index: Some(index),
            name: r.name.clone(),
            test,
            text,
            header,
            action,
            target,
            account: folder_account(r),
            scope: r.account.clone(),
            stop: r.stop,
            run_now: false,
            sent: r.sent,
            error: None,
            original: Some(r.clone()),
            server: None,
            extras: None,
        }
    }

    /// A rule on an account's server: a new one (moving to one of its folders, the first
    /// offered), or `existing` as MailCraft can say it.
    pub(crate) fn for_server(target: ServerTarget, existing: Option<&mailcraft_engine::model::organize::ServerRule>) -> RuleForm {
        let account = Some(target.account.clone());
        let extras = Some(ExtrasForm::of(&existing.map(|r| r.extras.clone()).unwrap_or_default()));
        match existing.and_then(|r| r.rule.as_ref()) {
            Some(rule) => RuleForm { server: Some(target), extras, ..RuleForm::from_rule(0, rule) },
            None => RuleForm {
                index: None,
                name: String::new(),
                test: RuleTest::Subject,
                text: String::new(),
                header: String::new(),
                action: RuleDo::MoveTo,
                target: String::new(),
                scope: account.clone(),
                account,
                stop: false,
                run_now: false,
                sent: false,
                error: None,
                original: None,
                server: Some(target),
                extras,
            },
        }
    }
}
