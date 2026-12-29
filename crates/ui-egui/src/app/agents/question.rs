//! The question an agent's command is asked about with (GHSA-j6hp-9m89-5m2c): its params bound
//! to what's selected, open and shown as it's asked, what it says the command does, in words,
//! and what it's tied to, which, changed by Allow, asks it again.

use super::*;

pub(super) mod acted_on;
pub(super) mod changed;
pub(super) mod settings;
pub(super) mod shown;
pub(super) mod unsaid;
pub(super) mod writing;

impl MailApp {
    /// `params` as the user is asked about them, naming what the command would act on now, so
    /// Allow acts on that, not on what's selected, open or shown by then (found in review: the
    /// selection, the message open and the folder shown could be changed while the question
    /// waited, by commands never asked about): the selected messages (`keys`; with none
    /// selected, it's refused: an empty selection bound nothing, and Allow acted on whatever
    /// was selected by then), the message open (`key`; with none open, it's refused, as an
    /// empty selection is) or in focus (likewise), the folder shown (`folder` and `account`,
    /// likewise) and the account shown (`account`).
    pub(super) fn agent_bound(&self, command: &str, mut params: Value) -> Result<Value, String> {
        let s = &*self.session.as_agent();
        let registry = s.registry();
        let Some(spec) = registry.get(command) else { return Ok(params) };
        let (on_selection, on_open_message, on_shown_account) = (spec.on_selection, spec.on_open_message, spec.on_shown_account);
        let (on_shown_folder, on_message_in_focus) = (spec.on_shown_folder, spec.on_message_in_focus);
        // Its own item named (`uid`), it acts on that, not on the message open: only a command
        // that takes one (found in the seventh review: `invite.respond` with a `uid` showed that
        // event, and answered the invitation open).
        let takes_uid = spec.params.contains("\"uid\"");
        let Some(o) = params.as_object_mut() else { return Ok(params) };
        // A value given is one: `null` is none given, and bound as that is; an empty or junk one
        // is refused (found in the seventh review: `null` or `""` left it to what was selected,
        // open or shown by the time it was allowed).
        let given = |o: &serde_json::Map<String, Value>, k: &str| o.get(k).filter(|v| !v.is_null()).cloned();
        let a_key = |v: &Value| v.as_str().and_then(MessageKey::from_id).is_some();
        let a_name = |v: &Value| v.as_str().is_some_and(|t| !t.trim().is_empty());
        // Each message once (found in the thirtieth review: one named hundreds of times was read
        // as often to ask about it).
        if let Some(keys) = o.get_mut("keys").and_then(Value::as_array_mut) {
            let mut seen = std::collections::HashSet::new();
            keys.retain(|k| k.as_str().and_then(MessageKey::from_id).is_none_or(|k| seen.insert(k)));
        }
        if on_selection {
            match given(o, "keys") {
                None if s.selection.is_empty() => return Err(format!("`{command}`: no messages are selected; name them (`keys`)")),
                None => _ = o.insert("keys".into(), json!(s.selection.iter().map(MessageKey::to_id).collect::<Vec<_>>())),
                Some(v) if v.as_array().is_some_and(|l| !l.is_empty() && l.iter().all(a_key)) => {}
                Some(_) => return Err(format!("`{command}`: `keys` names no messages")),
            }
            // Delete takes a conversation's row for the whole conversation: each of its messages
            // named now, asked about and deleted, and no other that comes in meanwhile (found in
            // the eighth review: never shown, they were deleted as the conversation was by then).
            if command == "mail.delete" {
                let keys: Vec<MessageKey> =
                    o.get("keys").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter_map(MessageKey::from_id).collect();
                o.insert("keys".into(), json!(s.with_conversations(&keys).iter().map(MessageKey::to_id).collect::<Vec<_>>()));
            }
        }
        if on_open_message {
            match (given(o, "uid"), given(o, "key")) {
                (Some(uid), _) if takes_uid && a_name(&uid) => {}
                (Some(_), _) => return Err(format!("`{command}`: `uid` isn't one it takes: it acts on the message open")),
                (None, None) => {
                    let Some(r) = s.reading.as_ref() else {
                        return Err(format!("`{command}`: no message is open; open one, or name it (`key`)"));
                    };
                    o.insert("key".into(), json!(r.key.to_id()));
                }
                (None, Some(key)) if a_key(&key) => {}
                (None, Some(_)) => return Err(format!("`{command}`: `key` names no message")),
            }
        }
        if on_message_in_focus {
            match given(o, "key") {
                None => {
                    let Some(k) = s.message_in_focus() else {
                        return Err(format!("`{command}`: no message has the focus; name one (`key`)"));
                    };
                    o.insert("key".into(), json!(k.to_id()));
                }
                Some(key) if a_key(&key) => {}
                Some(_) => return Err(format!("`{command}`: `key` names no message")),
            }
        }
        if on_shown_folder {
            match given(o, "folder") {
                None => {
                    let mailcraft_engine::View::Folder { account, folder } = &s.view else {
                        return Err(format!("`{command}`: no folder is shown; name it (`folder`, `account`)"));
                    };
                    o.insert("folder".into(), json!(folder));
                    if given(o, "account").is_none() {
                        o.insert("account".into(), json!(account));
                    }
                }
                // The account it's in, bound now too where none is named (found in the ninth
                // review: Add to folder took the account shown by the time it was allowed).
                Some(f) if a_name(&f) => {
                    if given(o, "account").is_none()
                        && let Some(a) = s.account_for(command)
                    {
                        o.insert("account".into(), json!(a.config.id));
                    }
                }
                Some(_) => return Err(format!("`{command}`: `folder` names no folder")),
            }
        }
        if on_shown_account {
            match given(o, "account") {
                None => {
                    if let Some(a) = s.account_for(command) {
                        o.insert("account".into(), json!(a.config.id));
                    }
                }
                Some(a) if a_name(&a) => {}
                Some(_) => return Err(format!("`{command}`: `account` names no account")),
            }
        }
        Ok(params)
    }

    /// The whole question about `command` with `params`, as things are: what it says, and what
    /// it's tied to. Worked out as the user is asked and again as they allow it, for every
    /// command (GHSA-j6hp-9m89-5m2c, found in the twenty-seventh review: what it said was made
    /// once, and few commands were tied to anything). Nothing in it may change by itself (a time
    /// is said whole, never as how long ago), or it would be asked again for ever.
    pub(crate) fn agent_question(&mut self, command: &str, params: &Value) -> (Vec<String>, String) {
        if command == "compose.checkNames" {
            self.session.ready_names();
        }
        // Tied to what's given as it is, a password in an address covered in the words alone.
        (self.described(command, &super::addresses::params(params)), self.agent_binding(command, params))
    }

    /// What `command` with `params` acts on that could change while the user is asked and
    /// isn't in its params: what any command does ([`mailcraft_engine::Session::acted_on_digest`]:
    /// the message being written among it), and the message a Send sends, the Quick Step done (by
    /// its name or its place, which another's deletion moves), the rules.
    fn agent_binding(&self, command: &str, params: &Value) -> String {
        let _agent = self.session.as_agent();
        let s = &self.session;
        let index = || params.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
        let own = match command {
            // The message being written as it is (found in review: its security changed on
            // whichever was being written by then).
            "compose.send" | "compose.security" => s.send_digest(),
            "quickStep.run" => s.quick_step_digest(params.get("name").and_then(Value::as_str), index()),
            // As it was asked about: the recipients written again, the Quick Step changed, the
            // events moved (found in the twenty-sixth review).
            "compose.hideRecipients" | "compose.expandGroup" | "compose.checkNames" => {
                Some(format!("{:?} {:?}", s.send_digest(), s.recipients_after(command, params)))
            }
            "quickStep.edit" => s.quick_step_digest(params.get("name").and_then(Value::as_str), None),
            "calendar.moveLocal" => {
                let text = |k: &str| params.get(k).and_then(Value::as_str);
                s.local_move(text("account"), text("calendar"))
                    .ok()
                    .map(|m| format!("{:?} {:?}", (&m.account, &m.calendar.id, &m.uids), s.local_move_meetings(&m)))
            }
            c if c.starts_with("rules.") => s.agent_rules_binding(c, params),
            c => c.strip_prefix("quickStep.").and_then(|n| n.parse::<usize>().ok()).and_then(|n| s.quick_step_digest(None, n.checked_sub(1))),
        };
        format!("{} {own:?}", s.acted_on_digest(command, params))
    }

    /// What a command does, as its question says it: in words ([`Self::described_in_words`]),
    /// then each param those leave out on a line of its own, whole ([`unsaid::params`]): nothing
    /// the run uses is in the JSON alone (found in the fifteenth review: round after round, a
    /// param a run used was left out of the words, and past the JSON's cut).
    fn described(&self, command: &str, params: &Value) -> Vec<String> {
        let words = self.described_in_words(command, params);
        // The message it acts on first, where what it does doesn't say it.
        let mut named = self.described_message(command, params);
        named.retain(|l| !words.contains(l));
        // `on` is said by which way it turns things (junk given for it isn't).
        let mut rest = params.clone();
        let mut on = None;
        if params.get("on").is_some_and(Value::is_boolean)
            && self.says_on(command, params)
            && let Some(given) = rest.as_object_mut()
        {
            on = given.remove("on");
        }
        let unsaid = super::unsaid::params(&rest, |without| {
            let mut without = without.clone();
            if let Some(given) = without.as_object_mut() {
                given.extend(on.iter().map(|on| ("on".to_string(), on.clone())));
            }
            self.described_in_words(command, &without) == words
        });
        // Whom it mails besides, apart from the words: a param that stops or changes that isn't
        // said by it (`notify`).
        let told = self.described_told(command, params).into_iter().chain(self.described_encryption(command, params));
        named.into_iter().chain(words).chain(told).chain(unsaid).collect()
    }

    /// What a command's params name, in words (issue #255: only the JSON was shown, a meeting
    /// as a uid and its occurrence in Unix seconds): the event or task, the occurrence, the
    /// messages, whom to, the account; the message a Send sends, and where a check of an
    /// account's settings signs in (GHSA-j6hp-9m89-5m2c: only in the JSON, or nowhere).
    fn described_in_words(&self, command: &str, params: &Value) -> Vec<String> {
        // What the agent's run would find, throughout (found in the ninth review: an event's
        // copy in an account kept from agents was named).
        let _agent = self.session.as_agent();
        let s = &self.session;
        use super::shown::{people, shown};
        // Whom a Quick Step forwards to, before the messages it acts on.
        let mut out = match command {
            "compose.send" => return self.described_send(),
            "compose.security" => return self.described_security(params),
            "account.check" => return self.described_check(params, true),
            "account.update" => self.described_check(params, false),
            "account.dav" => self.described_dav(params),
            "account.setAddress" => Self::described_address(params),
            "account.setSignature" => Self::described_signature(params),
            "account.setVacation" => Self::described_vacation(params),
            "account.details" => Self::described_details(params),
            "junk.edit" | "mail.notJunk" | "junk.neverBlockSender" | "junk.neverBlockDomain" | "junk.blockSender" => {
                self.described_safe(command, params)
            }
            "contact.create" | "contact.update" | "contact.fromMessage" => {
                let mut out = self.described_contact(command, params);
                out.extend(self.described_writing(command, params));
                out
            }
            "account.discover" => self.described_discovery(params),
            "templates.save" => self.described_template(params),
            "compose.discard"
            | "compose.close"
            | "compose.update"
            | "compose.removeAttachment"
            | "compose.attach"
            | "compose.pickName"
            | "compose.attachMessages"
            | "compose.insertPicture"
            | "compose.pasteHtml"
            | "compose.insertTemplate"
            | "compose.insertSignature"
            | "options.saveDrafts"
            | "outbox.undoSend"
            | "outbox.edit"
            | "note.update"
            | "task.update"
            | "task.regroup" => self.described_writing(command, params),
            "contact.delete"
            | "note.delete"
            | "task.delete"
            | "templates.remove"
            | "account.removeSignature"
            | "event.delete"
            | "quickStep.delete"
            | "searchFolder.delete"
            | "category.delete"
            | "meetings.removeRoom"
            | "meetings.removeHost"
            | "account.removeSharedMailbox"
            | "account.forgetCertificate"
            | "account.removeAddress" => self.described_deleted(command, params),
            "meetings.addRoom" | "meetings.addHost" | "meetings.defaultRoom" | "meetings.forAll" | "event.create" => {
                self.described_meetings(command, params)
            }
            // What it replaces of what the user wrote, too (found in the twenty-third review).
            "event.update" => {
                let mut out = self.described_meetings(command, params);
                out.extend(self.described_writing(command, params));
                out
            }
            "calendar.moveLocal" => self.described_move_local(params),
            "account.restartImport" => self.described_restart(params),
            "calendar.unsubscribe" | "calendar.closeShared" | "calendar.groupDelete" => self.described_calendar_gone(command, params),
            c if c.starts_with("feed.") => self.described_feed(command, params),
            "compose.hideRecipients" | "compose.expandGroup" | "compose.checkNames" => self.described_recipients(command, params),
            "quickStep.edit" => self.described_quick_edit(params),
            "account.readReceipt"
            | "account.onlineOnly"
            | "account.addSharedMailbox"
            | "view.confirmDelete"
            | "view.photoLocation"
            | "view.cleanLinks"
            | "view.messageNotes"
            | "view.senderAddresses"
            | "view.externalTag"
            | "compose.signaturePictures"
            | "account.useProviderServers"
            | "account.signatureDefaults" => self.described_setting(command, params),
            c if c.starts_with("rules.") => return self.described_rules(command, params),
            c if c.starts_with("ldap.") => self.described_ldap(command, params),
            c if c.starts_with("quickStep.") => self.described_quick_step(command, params),
            _ => Vec::new(),
        };
        // As given, as the run reads them ([`Session::agent_may_run`] refuses an id with spaces
        // around it: found in the twelfth review, trimmed here alone, one account's copy was
        // named and another's deleted).
        let text = |k: &str| params.get(k).and_then(Value::as_str).filter(|v| !v.trim().is_empty());
        let when = |t: i64| crate::i18n::date(&mailcraft_engine::model::dates::full_time(t, &s.clock));
        let occurrence = params.get("occurrence").and_then(Value::as_i64);
        // As it's sent, for a meeting passed on.
        let passed = s.meeting_passed_on(command, params);
        // The open invitation's, when it's none of the calendar's.
        if let Some(p) = passed.as_ref().filter(|_| text("uid").is_none()) {
            out.extend(self.described_parts(p));
        }
        if let Some(uid) = text("uid") {
            // The copy in the account named, as the run takes it (found in the eleventh review:
            // the first account's was named, another's deleted, its guests mailed); an event for
            // an event's command, a task for a task's (found in the thirteenth review: a task's
            // uid an event had too named the event).
            if command.starts_with("event.") || command.starts_with("invite.") {
                let event = passed.as_ref().map(|p| p.meeting.clone()).or_else(|| s.event_named(command, text("account"), uid));
                if let Some(e) = event {
                    out.push(tf!("Event: “{name}”, {when}", name = shown(&e.summary), when = when(e.start)));
                    // Named of one that doesn't repeat, it's the event itself.
                    if let Some(p) = &passed {
                        out.extend(self.described_parts(p));
                    } else if let Some(at) = occurrence.filter(|_| e.repeats()) {
                        out.extend(self.described_occurrence(command, text("account"), uid, at));
                    }
                }
            } else if command.starts_with("task.")
                && let Some(t) = s.find_task(uid)
            {
                out.push(tf!("Task: “{name}”", name = shown(&t.task.title)));
            }
        }
        let keys = params.get("keys").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        let named: Vec<&str> = text("key").into_iter().chain(keys).collect();
        out.extend(self.described_named(command, &named));
        // Mail outside the list is deleted alone, as `with_conversations` leaves it.
        let in_list = |k: &&str| MessageKey::from_id(k).is_some_and(|k| s.index_of(&k).is_some());
        if command == "mail.delete" && s.prefs.conversations && named.iter().all(in_list) {
            out.push(tl!("Whole conversations, every message in each").to_string());
        }
        // A list row's button, by its name there (found in the fifteenth review: asked about by
        // the message alone).
        if command == "list.rowAction" {
            let m = text("key").and_then(mailcraft_engine::model::MessageKey::from_id).and_then(|k| s.known_summary(&k));
            let flags = m.as_ref().map(|m| (m.flags.flagged, m.flags.seen, m.flags.pinned()));
            let (flagged, seen, pinned) = flags.unwrap_or_default();
            let action = match text("action") {
                Some("delete") => Some(tl!("Delete")),
                Some("archive") => Some(tl!("Archive")),
                Some("flag") => Some(tl!(if flagged { "Unflag" } else { "Flag" })),
                Some("read") => Some(tl!(if seen { "Mark unread" } else { "Mark read" })),
                Some("pin") => Some(tl!(if pinned { "Unpin" } else { "Pin" })),
                _ => None,
            };
            if let Some(action) = action {
                out.push(tf!("Action: {action}", action = action));
            }
        }
        // A delete for good, as the run decides it (found in the fifteenth review: never said).
        let for_good = match command {
            "mail.delete" => s.deletes_for_good(params),
            "list.rowAction" => {
                text("action") == Some("delete") && s.deletes_for_good(&json!({"keys": [params.get("key")], "permanent": params.get("permanent")}))
            }
            _ => false,
        };
        if for_good {
            out.push(tl!("For good, not to Deleted Items").to_string());
        }
        if let Some(to) = text("to") {
            out.push(tf!("To: {who}", who = people(to)));
        }
        out.extend(self.described_targets(command, params));
        out.extend(self.described_acted_on(command, params));
        out.extend(self.described_as_it_is(command, params));
        if let Some(a) = text("account").and_then(|a| s.account(a)) {
            out.push(tf!("Account: {email}", email = shown(&a.config.email)));
        }
        out
    }
}
