//! The open message's header: its subject and categories, the conversation, the sender card,
//! the follow-up line, the bars about the sender and the message, and what can be done with it
//! (an Outbox item's, a draft's, or Reply, Forward and the rest).

use super::*;

mod folding;

/// Which of the header is drawn: all of it, scrolling with the text; or, as Outlook keeps it at
/// the top of the pane while the text scrolls (issue #151), the part that stays (the subject,
/// who it's from and to, the bars about it, what can be done with it) or the part that scrolls
/// (the conversation, reactions, an invitation's card: each can be tall). On a card of the
/// conversation shown whole, all of it but the subject and the conversation's list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    All,
    Pinned,
    Scrolled,
    Card,
}

/// The header, against the right in a right-to-left interface, its rows from there (the message
/// itself goes the way its own text does). How tall what it drew is (none: nothing).
pub(super) fn header(s: &Session, st: &mut UiState, ui: &mut Ui, o: &Open<'_>, part: Part, acts: &mut Vec<Action>) -> f32 {
    let t = st.tokens;
    let r = o.r;
    let conversation = |ui: &mut Ui, acts: &mut Vec<Action>| {
        if r.thread.len().max(1) + r.aside.len() > 1 && !o.in_window {
            thread_list(s, &t, ui, &r.thread, &r.aside, &r.key, acts);
            ui.add_space(10.0);
        }
    };
    ui.with_layout(crate::bidi::column(), |ui| {
        if part == Part::Scrolled {
            conversation(ui, acts);
        } else {
            if part != Part::Card {
                subject_line(s, &t, ui, o, acts);
                ui.add_space(10.0);
            }
            if part == Part::All {
                conversation(ui, acts);
            }
            let beside = sender_card(s, st, ui, o, acts);
            ui.add_space(8.0);
            follow_up_line(s, &t, ui, o.summary);
            filed_line(s, &t, ui, o.summary);
            if let Some(w) = &r.warning {
                sender_warning(&t, ui, w);
            }
            if let Some(sec) = &r.security {
                security::security_bar(s, &t, ui, sec, (&r.key.account, &o.p.from.email), acts);
            }
            if let Some(name) = s.opened_file_name(&r.key) {
                opened_file_bar(&t, ui, name);
            }
            if let Some(w) = s.triage_suggestion(&r.key) {
                suggestion_bar(s, &t, ui, w, acts);
            }
            action_bar(s, st, ui, o, beside, acts);
            ui.add_space(if beside { 4.0 } else { 12.0 });
        }
        if part != Part::Pinned {
            reactions::reactions_row(s, &t, ui, &r.key, acts);
            if !o.in_window {
                invite_card(s, st, ui, &r.key, acts);
            }
        }
    })
    .response
    .rect
    .height()
}

/// What MailCraft's AI suggests for the message as it arrived (AI settings): applied
/// or dismissed here, and everything it suggests looked over when more wait.
fn suggestion_bar(s: &Session, t: &Tokens, ui: &mut Ui, w: &mailcraft_engine::TriageSuggestion, acts: &mut Vec<Action>) {
    let what = crate::dialogs::suggestion_said(s, w).join(" · ");
    let ids = json!({"ids": [w.id]});
    let button = |ui: &mut Ui, label: &str| {
        let r = ui.button(label);
        widgets::named(ui, &r, &format!("{}: {label}", tl!("Suggestion")), true, None);
        r.clicked()
    };
    egui::Frame::new().fill(t.chrome).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(Margin::symmetric(10, 6)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                icons::paint(ui.painter(), ir, Icon::Sparkle, t.accent);
                // Wrapped in a narrow window, its buttons under it.
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(tf!("MailCraft's AI suggests: {what}", what = what)).color(t.text)).wrap());
                    ui.horizontal_wrapped(|ui| {
                        if button(ui, tl!("Apply")) {
                            acts.push(Action::Run("mail.applySuggestions", ids.clone()));
                        }
                        if button(ui, tl!("Dismiss")) {
                            acts.push(Action::Run("mail.dismissSuggestions", ids.clone()));
                        }
                        if s.triage_suggestions().len() > 1 && button(ui, tl!("Review all…")) {
                            acts.push(Action::Dialog(crate::Dialog::Suggestions(Box::default())));
                        }
                    });
                });
            });
        },
    );
    ui.add_space(8.0);
}

/// Where the subject being changed is kept while it's typed: the message's, in the pane or its
/// window.
pub(crate) fn subject_edit_id(in_window: bool, key: &MessageKey) -> egui::Id {
    egui::Id::unique(("subject-edit", in_window, key.to_id()))
}

/// Whether message `key`'s subject box (in the pane or its window) holds the keyboard: it had it
/// when last drawn, or asks for it. Escape is the box's then, not the window's or the search's.
/// (egui gives up a box's keyboard to Escape before the pass that sees the key, so the box's
/// keeping its entry only while it has the keyboard is what tells: one drawn without it is put
/// away, [`subject_box`].)
pub(crate) fn subject_box_holds(ctx: &egui::Context, in_window: bool, key: &MessageKey) -> bool {
    ctx.data(|d| d.get_temp::<(String, bool)>(subject_edit_id(in_window, key)).is_some())
}

/// Whether message `o`'s subject can be changed here (issue #392).
fn subject_editable(s: &Session, o: &Open<'_>) -> bool {
    !s.is_feed_item(&o.r.key) && o.summary.is_some_and(|m| s.subject_refused_for(&o.r.key, m).is_none())
}

/// The subject made a box to type a new one in, the one it has in it, all of it selected.
fn start_subject_edit(ctx: &egui::Context, o: &Open<'_>) {
    ctx.data_mut(|d| d.insert_temp(subject_edit_id(o.in_window, &o.r.key), (o.p.subject.clone(), true)));
}

/// The subject (flagged: with a flag), and under it the message's categories. In a window of its
/// own, as Outlook's, a pencil beside it makes it a box to type a new one in (issue #392); the
/// pane's More has Edit subject.
fn subject_line(s: &Session, t: &Tokens, ui: &mut Ui, o: &Open<'_>, acts: &mut Vec<Action>) {
    let editable = subject_editable(s, o);
    let editing = ui.data(|d| d.get_temp::<(String, bool)>(subject_edit_id(o.in_window, &o.r.key))).filter(|_| editable);
    if let Some((text, focus)) = editing {
        subject_box(ui, t, o, text, focus, acts);
    } else {
        ui.with_layout(crate::bidi::row_from_start(egui::Align::Min), |ui| {
            let pencil = o.in_window && editable;
            let pencil_w = widgets::tiny_icon_button_width(ui);
            let beside = if pencil { pencil_w + ui.spacing().item_spacing.x } else { 0.0 };
            let room = (ui.available_width() - beside).max(0.0);
            ui.allocate_ui_with_layout(vec2(room, 0.0), crate::bidi::column(), |ui| {
                ui.set_max_width(room);
                ui.horizontal_wrapped(|ui| {
                    let subject = if o.p.subject.is_empty() { tl!("(no subject)") } else { o.p.subject.as_str() };
                    subject_heading(ui, subject, t, &subject_marks(s, subject));
                });
            });
            if pencil {
                // In the middle of the subject's first line (at its top, it sat above the words).
                let line = ui.fonts_mut(|f| f.row_height(&theme::semibold(crate::sizes::SUBTITLE)));
                ui.allocate_ui_with_layout(vec2(pencil_w, line), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if widgets::tiny_icon_button(ui, Icon::Edit, "Edit subject", t).clicked() {
                        start_subject_edit(ui.ctx(), o);
                    }
                });
            }
        });
    }
    if let Some(m) = o.summary {
        let cats = s.categories_of(m);
        if !cats.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for c in cats {
                    let color = theme::category_color(c.color, t.dark);
                    // One not in the list (another program's tag): outlined, and a
                    // click names it and gives it a colour, keeping its keyword.
                    let listed = s.category_with_keyword(&c.keyword).is_some();
                    let frame = if listed {
                        egui::Frame::new().fill(color.gamma_multiply(0.18))
                    } else {
                        egui::Frame::new().stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
                    };
                    let chip = frame.corner_radius(10).inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
                        ui.label(RichText::new(crate::i18n::category(&c.name)).color(color).small());
                    });
                    if !listed {
                        let r = chip
                            .response
                            .interact(Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(tl!("Not in the category list: click to name it and choose its colour"));
                        if r.clicked() {
                            acts.push(Action::Dialog(crate::Dialog::name_keyword(&c.keyword)));
                        }
                    }
                }
            });
        }
    }
}

/// The subject being changed: Enter or a click elsewhere keeps it (Undo puts the old one back),
/// Escape leaves it as it was.
fn subject_box(ui: &mut Ui, t: &Tokens, o: &Open<'_>, mut text: String, mut focus: bool, acts: &mut Vec<Action>) {
    let id = subject_edit_id(o.in_window, &o.r.key);
    // Asked before the box sees the key: it gives up the focus to Escape too.
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    // Enter while an input method composes ends the composition: the box mustn't take it as
    // keeping the subject (egui's box gives up the keyboard to it whatever it's for).
    if crate::look::fields::input_method_composing(ui, id.with("box")) {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    }
    let resp = ui.add(
        widgets::line_edit(&mut text)
            .id(id.with("box"))
            .hint_text(tl!("Subject"))
            .font(theme::semibold(crate::sizes::SUBTITLE))
            .text_color(t.text)
            .char_limit(mime::SUBJECT_MAX)
            .desired_width(f32::INFINITY),
    );
    // What a screen reader says it's for (its hint isn't said).
    ui.ctx().accesskit_node_builder(resp.id, |n| n.set_label(tl!("Subject")));
    let pending = focus;
    crate::look::fields::focus_selecting_all(ui, &resp, &text, &mut focus);
    // Without the keyboard, none asked for, and not given up now (where a click elsewhere keeps
    // it): left behind, as the window went on to another message and back. Put away, as
    // Escape would, so it holds neither Escape nor the window's keys.
    let left_behind = !pending && !resp.lost_focus() && !ui.memory(|m| m.has_focus(resp.id));
    if left_behind || (escape && (resp.has_focus() || resp.lost_focus())) {
        ui.data_mut(|d| d.remove::<(String, bool)>(id));
    } else if resp.lost_focus() {
        ui.data_mut(|d| d.remove::<(String, bool)>(id));
        if text != o.p.subject {
            acts.push(Action::Run("mail.editSubject", json!({"key": o.r.key.to_id(), "subject": text})));
        }
    } else {
        ui.data_mut(|d| d.insert_temp(id, (text, focus)));
    }
}

/// The sender card: the avatar, who it's from (External, Add to contacts), To and Cc, and at its
/// end what can be done with the message (Reply, Reply all, Forward, React, More) over the date,
/// or the date under them when the pane is too narrow. Whether the message's actions are in it.
fn sender_card(s: &Session, st: &UiState, ui: &mut Ui, o: &Open<'_>, acts: &mut Vec<Action>) -> bool {
    let t = &st.tokens;
    let p = o.p;
    let actions = has_actions(s, o);
    let of_feed = s.is_feed_item(&o.r.key);
    let actions_w = actions_w(of_feed);
    let mut drawn = false;
    ui.horizontal_top(|ui| {
        let (ar, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
        crate::photos::avatar(ui, s, ar.center(), 20.0, &p.from.email, &p.from.initials(), theme::avatar_color(&p.from.email, t.dark));
        ui.add_space(4.0);
        // The date to the right, with room kept for it (the address ran under it in a
        // narrow pane); under the sender when the pane is too narrow for both.
        let when = o.summary.map_or(p.date, |m| if p.date > 0 { p.date } else { m.date });
        // None at all (a message file without one): no date, rather than 1970's.
        let when = if when > 0 { crate::i18n::date(&dates::when_text(when, &s.clock)) } else { String::new() };
        let date = egui::WidgetText::from(RichText::new(when).color(t.dim).small()).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Small,
        );
        // The date on the name's line, before the actions, when there's room for both (under
        // them, it sat on the To and Cc lines, off the name's).
        let inline = actions && ui.available_width() - actions_w - date.size().x - 12.0 - 16.0 >= 260.0;
        let end = if inline {
            actions_w + 12.0 + date.size().x
        } else if actions {
            date.size().x.max(actions_w)
        } else {
            date.size().x
        };
        let rest = ui.available_width() - end - 16.0;
        let beside = rest >= 200.0;
        let room = if beside { rest } else { ui.available_width() };
        ui.allocate_ui_with_layout(vec2(room, 0.0), crate::bidi::column(), |ui| {
            ui.set_max_width(room);
            // To and Cc close under the name (each line took a control's height and more).
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.spacing_mut().interact_size.y = 16.0;
            ui.horizontal_wrapped(|ui| {
                let from = RichText::new(p.from.display()).font(theme::semibold(crate::sizes::BODY)).color(t.text);
                // (A news feed's item is from a web site: nobody to write to, or to keep.)
                if of_feed {
                    ui.label(from);
                } else {
                    let name = person_link(ui, t, from);
                    person_menus(s, t, &name, &p.from, acts);
                }
                if !p.from.name.is_empty() {
                    ui.label(RichText::new(format!("<{}>", p.from.email)).color(t.dim));
                }
                // From outside the organisation (issue #29, with the tag on).
                if !of_feed && s.is_external(&p.from.email) {
                    let _ = external_tag(ui, t);
                }
                let known = known_contact(s, &p.from.email).is_some();
                if !known && !of_feed && !p.from.email.is_empty() && widgets::tiny_icon_button(ui, Icon::PersonAdd, "Add to contacts", t).clicked() {
                    acts.push(Action::Dialog(crate::Dialog::contact_from(&p.from)));
                }
            });
            // Each list on one line at first, as many as fit and "+N more", which unfolds both
            // (seven lines of names stood between the sender and the text: issue #430); "Show
            // fewer" at their end folds them again.
            let lists = [(tl!("To:"), &p.to), (tl!("Cc:"), &p.cc)];
            let unfolded_id = egui::Id::unique("people-unfolded").with((o.in_window, o.r.key.to_id()));
            let unfolded = ui.data(|d| d.get_temp::<bool>(unfolded_id)).unwrap_or(false);
            let width = ui.available_width();
            let folded: Vec<usize> = lists.iter().map(|(label, list)| people_fitting(ui, label, list, width)).collect();
            let folds = lists.iter().zip(&folded).any(|((_, list), n)| *n < list.len());
            let last = lists.iter().rposition(|(_, list)| !list.is_empty());
            for (k, ((label, list), fits)) in lists.iter().zip(&folded).enumerate() {
                if list.is_empty() {
                    continue;
                }
                let shown = if unfolded { list.len().min(MAX_PEOPLE_SHOWN) } else { *fits };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Room after the words, not a space in them: in a right-to-left interface the
                    // space was on their other side, and the name touched them.
                    let room = 4.0;
                    // Apart from the names after it (issue #514).
                    ui.label(RichText::new(*label).color(t.dim).font(list_label()));
                    ui.add_space(room);
                    for (i, a) in list.iter().take(shown).enumerate() {
                        if i > 0 {
                            ui.label(RichText::new(";").color(t.dim).small());
                            ui.add_space(room);
                        }
                        let r = person_link(ui, t, RichText::new(a.display()).color(t.dim).small());
                        person_menus(s, t, &r, a, acts);
                    }
                    if !unfolded && shown < list.len() {
                        ui.add_space(room);
                        let more = format!("+{}", tf!("{n} more", n = list.len() - shown));
                        if fold_link(ui, t, more).on_hover_text(tl!("Show all")).clicked() {
                            ui.data_mut(|d| d.insert_temp(unfolded_id, true));
                        }
                    } else if list.len() > MAX_PEOPLE_SHOWN {
                        let more = list.len() - MAX_PEOPLE_SHOWN;
                        ui.label(RichText::new(tf!(" and {n} more", n = more)).color(t.dim).small()).on_hover_text(addr::format_list(list));
                    }
                    if unfolded && folds && last == Some(k) {
                        ui.add_space(room * 2.0);
                        if fold_link(ui, t, tl!("Show fewer").to_string()).clicked() {
                            ui.data_mut(|d| d.insert_temp(unfolded_id, false));
                        }
                    }
                });
            }
            if !beside {
                ui.label(date.clone());
            }
        });
        if beside {
            ui.with_layout(crate::bidi::row_from_end(egui::Align::Min), |ui| {
                // At the row's end, the date under the actions' end.
                let end = if crate::i18n::current().rtl() { egui::Align::Min } else { egui::Align::Max };
                if inline {
                    ui.allocate_ui_with_layout(vec2(actions_w, 32.0), crate::bidi::row_from_start(egui::Align::Center), |ui| {
                        message_actions(s, st, ui, o, acts);
                    });
                    drawn = true;
                    ui.add_space(12.0);
                    ui.allocate_ui_with_layout(vec2(date.size().x, 32.0), crate::bidi::row_from_end(egui::Align::Center), |ui| {
                        ui.label(date);
                    });
                    return;
                }
                ui.with_layout(egui::Layout::top_down(end), |ui| {
                    if actions {
                        ui.allocate_ui_with_layout(vec2(actions_w, 32.0), crate::bidi::row_from_start(egui::Align::Center), |ui| {
                            message_actions(s, st, ui, o, acts);
                        });
                        drawn = true;
                    }
                    ui.with_layout(crate::bidi::row_from_end(egui::Align::Min), |ui| {
                        ui.label(date);
                    });
                });
            });
        }
    });
    drawn
}

/// How "To:" and "Cc:" are written.
fn list_label() -> egui::FontId {
    theme::semibold(crate::sizes::CAPTION)
}

/// How many of `list` fit on one line `width` wide after `label`, with "+N more" after them
/// when that's not all (at least one: a name too long for the line wraps); all of them when they
/// fit (issue #430). Measured as [`sender_card`] draws them: small, a ";" and 4 points between.
fn people_fitting(ui: &Ui, label: &str, list: &[EmailAddress], width: f32) -> usize {
    let small = egui::TextStyle::Small.resolve(ui.style());
    let w = |text: String| ui.painter().layout_no_wrap(text, small.clone(), Color32::WHITE).size().x;
    let sep = w(";".into()) + 4.0;
    let names: Vec<f32> = list.iter().take(MAX_PEOPLE_SHOWN).map(|a| w(a.display().to_string())).collect();
    let start = ui.painter().layout_no_wrap(label.to_string(), list_label(), Color32::WHITE).size().x + 4.0;
    let all = start + names.iter().sum::<f32>() + sep * names.len().saturating_sub(1) as f32;
    if names.len() == list.len() && all <= width {
        return list.len();
    }
    let more = |hidden: usize| 4.0 + w(format!("+{}", tf!("{n} more", n = hidden))) + 2.0 * ui.spacing().button_padding.x;
    let mut used = start;
    let mut k = 0;
    for (i, nw) in names.iter().enumerate() {
        let add = nw + if i > 0 { sep } else { 0.0 };
        if used + add + more(list.len() - i - 1) > width {
            break;
        }
        used += add;
        k = i + 1;
    }
    k.max(1).min(list.len())
}

/// "+N more" or "Show fewer" by a message's To and Cc: a link's colour, small.
fn fold_link(ui: &mut Ui, t: &Tokens, text: String) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(t.accent).small()).frame(false))
}

/// The width of a message's actions: five buttons, two points apart; of a feed's item, three.
fn actions_w(of_feed: bool) -> f32 {
    let n = if of_feed { 3.0 } else { 5.0 };
    n * 32.0 + (n - 1.0) * 2.0
}

/// More's items of MailCraft's AI, once a model is set up (the account's setting decides if its
/// mail may go to it: a notice says why not): the message summed up, translated, or its dates
/// and tasks found; and research in a chat, with the web tools the person added (MCP servers).
fn ai_items(s: &Session, ui: &mut Ui, key: &mailcraft_engine::model::MessageKey, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() {
        return;
    }
    let language = crate::i18n::current().code();
    for (label, id) in
        [("Summarize with AI", "mail.summarize"), ("Translate with AI", "mail.translate"), ("Find dates and tasks with AI", "mail.facts")]
    {
        if ui.button(tl!(label)).clicked() {
            acts.push(Action::Run(id, json!({"key": key.to_id(), "language": language})));
            ui.close();
        }
    }
    if ui.button(tl!("Research with AI")).clicked() {
        let text = tl!(
            "Research this thread: background on its subject, the people and companies in it, and its links, with the web tools you have. Say where each thing came from."
        );
        let context = vec![mailcraft_engine::ContextItem::Message { id: key.to_id() }];
        acts.push(Action::AskAiNow { text: text.to_string(), context });
        ui.close();
    }
}

/// Whether the message has Reply, Forward and the rest over it (not an Outbox item or a draft,
/// which have their own; not in a window of its own, whose ribbon has them).
fn has_actions(s: &Session, o: &Open<'_>) -> bool {
    !o.in_window
        && s.outbox_entry(&o.r.key).is_none()
        && s.view_role() != Some(mailcraft_engine::model::FolderRole::Drafts)
        && o.summary.is_none_or(|m| !m.flags.draft)
}

/// Reply, Reply all, Forward, React and More (the rest, in a menu): borderless icons, as
/// Windows' own apps draw a pane's commands (eight bordered buttons with their words took two
/// rows of a narrow pane, or of a German one).
fn message_actions(s: &Session, st: &UiState, ui: &mut Ui, o: &Open<'_>, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let (r, p) = (o.r, o.p);
    ui.spacing_mut().item_spacing.x = 2.0;
    // An item of a news feed (issue #543) is from nobody to answer: the page it's of instead.
    let of_feed = s.is_feed_item(&r.key);
    if of_feed {
        if crate::feeds::has_page(ui.ctx(), s, &r.key) && widgets::icon_action(ui, Icon::Globe, "Open web page", &t).clicked() {
            acts.push(crate::feeds::open_page());
        }
    } else {
        if widgets::icon_action(ui, Icon::Reply, "Reply", &t).clicked() {
            acts.push(Action::Run("mail.reply", json!({})));
        }
        if widgets::icon_action(ui, Icon::ReplyAll, "Reply all", &t).clicked() {
            acts.push(Action::Run("mail.replyAll", json!({})));
        }
    }
    if widgets::icon_action(ui, Icon::Forward, "Forward", &t).clicked() {
        acts.push(Action::Run("mail.forward", json!({})));
    }
    // Not to a reaction itself, a list's mail, or encrypted mail (it would go unencrypted).
    if !of_feed && o.summary.is_none_or(|m| m.reaction.is_empty() && !m.bulk) && !p.bulk && r.security.as_ref().is_none_or(|sec| sec.lock.is_none()) {
        reactions::react_button(ui, &t, acts);
    }
    // More, as Outlook's ⋯: Snooze, Print, Save and the rest.
    let more = widgets::icon_more(ui, "More actions", &t);
    crate::menus::drop_down(&more).show(|ui| {
        // Issue #274: Snooze beside the message, as the ribbon's (what's selected: the message
        // open).
        if !s.selection.is_empty() {
            crate::menus::submenu(ui, tl!("Snooze"), |ui| crate::organize::snooze_menu(ui, s, &t, acts));
        }
        if ui.button(tl!("Print")).on_hover_text(tl!("Print, or open as a PDF to print from the viewer")).clicked() {
            acts.push(Action::Print);
            ui.close();
        }
        // Issue #323: the system's print dialog shows no pages; this shows it as it prints.
        if ui.button(tl!("Print preview")).clicked() {
            acts.push(Action::PrintPreview);
            ui.close();
        }
        if ui.button(tl!("Save as PDF…")).clicked() {
            acts.push(Action::ExportPdf);
            ui.close();
        }
        if ui.button(tl!("Save as email (.eml)…")).clicked() {
            acts.push(Action::SaveMessage);
            ui.close();
        }
        ui.separator();
        if !of_feed && ui.button(tl!("Reply with meeting")).clicked() {
            acts.push(Action::Dialog(crate::Dialog::meeting_from(s, p)));
            ui.close();
        }
        // The message made into an event or a task of the user's own (issue #297).
        if ui.button(tl!("Create event")).clicked() {
            acts.push(Action::Dialog(crate::Dialog::event_from(s, p)));
            ui.close();
        }
        if ui.button(tl!("Create task")).clicked() {
            acts.push(Action::Dialog(crate::Dialog::task_from(s, p, s.summary(&r.key))));
            ui.close();
        }
        if ui.button(tl!("Forward as attachment")).clicked() {
            acts.push(Action::Run("mail.forwardAsAttachment", json!({})));
            ui.close();
        }
        // One the user sent, as a new message with the same recipients, text and files.
        if s.sent_by_me(&r.key) && ui.button(tl!("Send again")).clicked() {
            acts.push(Action::Run("mail.sendAgain", json!({"key": r.key.to_id()})));
            ui.close();
        }
        // The subject made a box to type a new one in (issue #392).
        if subject_editable(s, o) && ui.button(tl!("Edit subject")).clicked() {
            start_subject_edit(ui.ctx(), o);
            ui.close();
        }
        if ui.button(tl!("View message source")).clicked() {
            acts.push(Action::Run("message.source", json!({"key": r.key.to_id()})));
            ui.close();
        }
        plain_text_check(s, st, ui, &r.key, p, acts);
        ai_items(s, ui, &r.key, acts);
        // In the dark theme: the message on a light page or the dark one (issue #109), here
        // rather than a row of its own over the text.
        if t.dark {
            let mut light = s.prefs.light_messages;
            if ui.checkbox(&mut light, tl!("Show messages on a light background")).clicked() {
                acts.push(Action::Run("view.lightMessages", json!({})));
                ui.close();
            }
        }
    });
}

/// What Outlook says above a message: its follow-up date, its importance.
fn follow_up_line(s: &Session, t: &Tokens, ui: &mut Ui, summary: Option<&Summary>) {
    let due = summary.and_then(|m| s.follow_up_due(m));
    let flagged = summary.is_some_and(|m| m.flags.flagged);
    let complete = summary.is_some_and(|m| m.flags.follow_up_complete());
    let importance = summary.map_or(0, |m| m.importance);
    if !(flagged || complete || importance != 0) {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if complete {
            let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            icons::paint(ui.painter(), ir, Icon::Done, t.dim);
            // A bar's words, not sentences: no full stops, its parts joined by " · ".
            let text = match summary.and_then(|m| s.follow_up_done(m)) {
                Some(d) => tf!("Completed on {date}", date = crate::i18n::date(&dates::day_short(d, &s.clock))),
                None => tl!("Completed").to_string(),
            };
            ui.label(RichText::new(text).color(t.dim).small());
            ui.add_space(10.0);
        }
        if flagged {
            let today = dates::today(&s.clock);
            let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            icons::paint(ui.painter(), ir, Icon::Flag, t.flag);
            let text = match due {
                Some(d) if d < today => {
                    tf!("Follow up · Overdue: it was due {date}", date = crate::i18n::date(&dates::day_short(d, &s.clock)))
                }
                Some(d) if d == today => tl!("Follow up · Due today").to_string(),
                Some(d) => tf!("Follow up · Due {date}", date = crate::i18n::date(&dates::day_short(d, &s.clock))),
                None => tl!("Follow up").to_string(),
            };
            let overdue = due.is_some_and(|d| d < today);
            ui.label(RichText::new(text).color(if overdue { t.danger } else { t.dim }).small());
            ui.add_space(10.0);
        }
        if importance > 0 {
            ui.label(RichText::new(tl!("This message was sent with high importance.")).color(t.danger).small());
        } else if importance < 0 {
            ui.label(RichText::new(tl!("This message was sent with low importance.")).color(t.dim).small());
        }
    });
    ui.add_space(6.0);
}

/// Above a document MailCraft's AI filed as a message (fork issue 228): who it reads as being
/// from sent nothing. Said of what this computer filed itself, never of what a message claims.
fn filed_line(s: &Session, t: &Tokens, ui: &mut Ui, summary: Option<&Summary>) {
    let Some(filed) = summary.and_then(|m| s.filed_by_ai(m)) else { return };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icons::paint(ui.painter(), ir, Icon::Sparkle, t.dim);
        let day = dates::day_short(s.clock.local_day(filed.at), &s.clock);
        let text = tf!("Filed by MailCraft's AI from {source} on {date}", source = filed.source, date = crate::i18n::date(&day));
        ui.label(RichText::new(text).color(t.dim).small());
    });
    ui.add_space(6.0);
}

/// What a message in the Outbox is told to be waiting for. One the server refused for good
/// isn't waiting: it isn't tried again as it is (it read as one whose last try failed).
fn outbox_says(item: &mailcraft_engine::store::OutboxItem, s: &Session) -> String {
    match item.error.as_deref() {
        // MailCraft's own reason whole (it ends in where to go), a server's words shortened.
        Some(e) if item.refused => tf!("Not sent: {error}", error = crate::i18n::fixed_reason(e).unwrap_or_else(|| widgets::shorten(e, 140))),
        Some(e) if crate::i18n::fixed_reason(e).is_some() => tf!("Waiting in the Outbox. Last try: {error}", error = crate::i18n::error(e)),
        Some(e) if e != "offline" => tf!("Waiting in the Outbox. Last try: {error}", error = widgets::shorten(e, 140)),
        _ if item.not_before > s.clock.now => {
            tf!("Held in the Outbox: it will be sent {when}.", when = crate::i18n::date(&dates::when_text(item.not_before, &s.clock)))
        }
        _ => tl!("Waiting in the Outbox: it will be sent when you're back online.").to_string(),
    }
}

/// Whether the message is in Drafts: its own folder says, in a window of its own (the main window
/// on Drafts, any message's window had a draft's Edit and Delete).
fn in_drafts(s: &Session, o: &Open<'_>) -> bool {
    let drafts = Some(mailcraft_engine::model::FolderRole::Drafts);
    if o.in_window { s.folder(&o.r.key.account, &o.r.key.folder).map(|f| f.role) == drafts } else { s.view_role() == drafts }
}

/// What can be done with the message: one waiting in the Outbox is sent now, edited or deleted;
/// a draft is carried on with or deleted; other mail is answered, printed, saved and the rest
/// (not in a window of its own, whose ribbon has them).
fn action_bar(s: &Session, st: &UiState, ui: &mut Ui, o: &Open<'_>, beside: bool, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let r = o.r;
    if let Some((_, item)) = s.outbox_entry(&r.key) {
        egui::Frame::new().fill(t.warn.gamma_multiply(0.12)).corner_radius(crate::sizes::SURFACE_RADIUS).inner_margin(Margin::symmetric(10, 6)).show(
            ui,
            |ui| {
                ui.label(RichText::new(outbox_says(&item, s)).color(t.text));
            },
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::pill_button(ui, Icon::Send, "Send now", &t).clicked() {
                acts.push(Action::Run("outbox.send", json!({"key": r.key.to_id()})));
            }
            if widgets::pill_button(ui, Icon::Edit, "Edit", &t).clicked() {
                acts.push(Action::Run("outbox.edit", json!({"key": r.key.to_id()})));
            }
            if widgets::pill_button(ui, Icon::Delete, "Delete", &t).clicked() {
                acts.push(Action::Run("mail.delete", json!({})));
            }
        });
    } else if in_drafts(s, o) || o.summary.is_some_and(|m| m.flags.draft) {
        // A draft: carried on with, as it was saved.
        egui::Frame::new().fill(t.accent_soft).corner_radius(crate::sizes::SURFACE_RADIUS).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tl!("Not sent yet: this is a draft.")).color(t.text));
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::pill_button(ui, Icon::Edit, "Edit", &t).clicked() {
                acts.push(Action::Run("draft.edit", json!({"key": r.key.to_id()})));
            }
            if widgets::pill_button(ui, Icon::Delete, "Delete", &t).clicked() {
                acts.push(Action::Run("mail.delete", json!({})));
            }
        });
    } else if !beside && has_actions(s, o) {
        // A pane too narrow for them beside who it's from: on a row of their own.
        ui.horizontal(|ui| message_actions(s, st, ui, o, acts));
    }
}

/// The messages of the open one's conversation, the oldest first: those in this list, and the
/// user's own from Sent Items (`aside`, issue #148), dimmed with their folder's name and opened
/// in a window of their own, as Outlook shows a conversation's messages from other folders. A long
/// one folds its middle ([`folding`], issue #412).
fn thread_list(
    s: &Session,
    t: &Tokens,
    ui: &mut Ui,
    thread: &[MessageKey],
    aside: &[mailcraft_engine::model::SharedSummary],
    open: &MessageKey,
    acts: &mut Vec<Action>,
) {
    let here: Vec<&Summary> =
        if thread.is_empty() { s.summary(open).into_iter().collect() } else { thread.iter().filter_map(|k| s.summary(k)).collect() };
    let mut rows: Vec<(&Summary, bool)> = here.into_iter().map(|m| (m, false)).chain(aside.iter().map(|m| (&**m, true))).collect();
    rows.sort_by_key(|(m, _)| m.when());
    let folded = folding::lines(ui, &rows, open);
    // A plain list under its caption, as the message's own parts are (it was a box of its own, a
    // fourth kind of container in the pane).
    egui::Frame::new().inner_margin(Margin::symmetric(0, 2)).show(ui, |ui| {
        let caption = RichText::new(tf!("{n} messages in this conversation", n = rows.len())).color(t.dim).small();
        if folded.unfolded {
            // As high as the caption alone, so nothing moves as it unfolds.
            ui.scope(|ui| {
                ui.spacing_mut().interact_size.y = ui.text_style_height(&egui::TextStyle::Small);
                crate::bidi::horizontal(ui, |ui| {
                    ui.label(caption);
                    if ui.link(RichText::new(tl!("Show fewer")).color(t.accent).small()).clicked() {
                        folding::unfold(ui, false);
                    }
                });
            });
        } else {
            ui.label(caption);
        }
        ui.add_space(2.0);
        for line in folded.lines {
            let (m, sent) = match line {
                folding::Line::More(n) => {
                    if folding::more_row(ui, t, n).clicked() {
                        folding::unfold(ui, true);
                    }
                    continue;
                }
                folding::Line::Message(i) => match rows.get(i) {
                    Some(&row) => row,
                    None => continue,
                },
            };
            let k = &m.key;
            let current = k == open;
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
            if current || resp.hovered() {
                ui.painter().rect_filled(rect, 4.0, if current { t.accent_soft } else { t.hover_row });
            }
            let font = if !m.flags.seen && !sent { theme::semibold(crate::sizes::BODY) } else { theme::regular(crate::sizes::BODY) };
            let p = ui.painter_at(rect);
            // Who, the first words and when, each in its own room: the words ran on under
            // the time in a narrow pane, and a long name under the words. One from Sent
            // Items says so before its time.
            let folder = sent
                .then(|| s.account(&k.account).and_then(|a| a.folder(mailcraft_engine::model::FolderRole::Sent)).map(crate::i18n::folder))
                .flatten();
            let date = crate::i18n::date(&dates::list_time(m.when(), &s.clock));
            let when = p.layout_no_wrap(folder.map_or(date.clone(), |f| format!("{f} · {date}")), theme::regular(crate::sizes::CAPTION), t.dim);
            let who = widgets::one_line(ui, m.from.display(), font, if sent { t.dim } else { t.text }, 154.0);
            let mid = |g: &egui::Galley| rect.center().y - g.size().y / 2.0;
            let room = rect.width() - 170.0 - when.size().x - 20.0;
            // Placed as for left to right, mirrored in Arabic and Hebrew: who at the right, when
            // at the left, as the message list has them.
            let mr = crate::bidi::Mirror::new(rect);
            let at = |x: f32, g: &egui::Galley| egui::pos2(mr.start(x, g.size().x), mid(g));
            p.galley(at(rect.left() + 8.0, &who), who, t.text);
            if room > 24.0 {
                let words = widgets::one_line(ui, &m.preview, theme::regular(crate::sizes::CAPTION), t.dim, room);
                p.galley(at(rect.left() + 170.0, &words), words, t.dim);
            }
            p.galley(at(rect.right() - 8.0 - when.size().x, &when), when, t.dim);
            if resp.clicked() && sent {
                acts.push(Action::Run("message.popOut", json!({"key": k.to_id()})));
            } else if resp.clicked() && !current {
                acts.push(Action::Open(k.clone()));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailcraft_engine::store::OutboxItem;

    /// A message the server refused for good says it wasn't sent, not that it waits in the
    /// Outbox after a last try (it isn't tried again); one a try failed for, one held until
    /// later and one waiting for the connection say what they said.
    #[test]
    fn a_message_refused_for_good_isnt_said_to_wait() {
        let s = Session::open(None, mailcraft_engine::model::dates::Clock::new(1_760_000_000, 0));
        let item = |error: Option<&str>, refused: bool| OutboxItem { error: error.map(str::to_string), refused, ..Default::default() };
        assert_eq!(outbox_says(&item(Some("550 no such user"), true), &s), "Not sent: 550 no such user");
        assert_eq!(outbox_says(&item(Some("connection reset"), false), &s), "Waiting in the Outbox. Last try: connection reset");
        assert_eq!(outbox_says(&item(Some("offline"), false), &s), "Waiting in the Outbox: it will be sent when you're back online.");
        assert_eq!(outbox_says(&item(None, false), &s), "Waiting in the Outbox: it will be sent when you're back online.");
        let later = OutboxItem { not_before: s.clock.now + 3600, ..Default::default() };
        assert!(outbox_says(&later, &s).starts_with("Held in the Outbox: it will be sent "), "{}", outbox_says(&later, &s));
    }
}
