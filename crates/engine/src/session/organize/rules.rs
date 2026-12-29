//! Inbox rules: kept, checked, saved to and read from a file, and run on mail as it arrives (or
//! now, on a folder's mail), their actions made ordinary changes; a message whose rules wait on
//! MailCraft's AI's answer to a rule's question runs on once it comes (`ai/rule_questions.rs`).

use std::collections::BTreeSet;

use mailcraft_model::organize::{KEPT_HEADER_NAMES, rule_header_names};

use super::*;
use crate::session::accounts::feeds::FEED_RULES;

/// The most sources **Run now** reads for the headers rules name (gap 24), read on the thread
/// the window runs on: each whole, with its attachments. Mail past them isn't tested on those
/// headers this time (a rule on them leaves it).
pub(crate) const RUN_NOW_SOURCES: usize = 1000;

/// What running the rules on some mail did: the messages not to announce, how many a rule
/// matched, and how many wait on MailCraft's AI.
#[derive(Default)]
struct RulesRan {
    quiet: Vec<MessageKey>,
    matched: usize,
    waiting: usize,
}

/// What rules copy (issue #494): each message's copies, the moves made once those are there,
/// and a folder a copy couldn't go to, being gone.
#[derive(Default)]
struct Copying {
    copies: Vec<(MessageKey, Vec<(String, String)>)>,
    after: Vec<(MessageKey, (String, String))>,
    no_folder: Option<String>,
}

impl Session {
    pub fn set_rules(&mut self, mut rules: Vec<Rule>) -> CmdResult {
        // An AI agent's rules in place of these: those of accounts kept from it stay, which it
        // never saw (found in review: replaced, they went).
        if self.for_agent.get() {
            let kept: Vec<Rule> =
                self.rules.iter().filter(|r| r.account.as_ref().is_some_and(|a| !self.agent_sees(a)) && !rules.contains(r)).cloned().collect();
            rules.extend(kept);
        }
        self.check_rules(&rules)?;
        let before = rule_header_names(&self.rules);
        self.rules = rules;
        // Told before the save, which can fail: the rules run as they are now all the same, and
        // `before` is taken from them next time, so a later save of the same names said nothing.
        self.keep_rule_headers(&before);
        self.save_rules()?;
        Ok(serde_json::json!({ "rules": self.rules.len() }))
    }

    /// The rules written as they are.
    pub(crate) fn save_rules(&self) -> Result<(), CmdError> {
        match &self.store {
            Some(store) => store.save_doc(RULES_DOC, &self.rules).map_err(|e| CmdError::Failed(format!("the rules couldn't be saved: {e}"))),
            None => Ok(()),
        }
    }

    /// Undo: a rule deleted (`now` none) put back at its place `at` (or last, when there are
    /// fewer rules now), or one changed to `now` put back as it `was`: not once that one has
    /// changed again, or gone.
    pub(crate) fn rule_back(&mut self, at: usize, was: Rule, now: Option<Rule>) -> CmdResult {
        let mut rules = self.rules.clone();
        let name = was.name.clone();
        match now {
            None => rules.insert(at.min(rules.len()), was),
            Some(now) => {
                let changed = rules.iter_mut().find(|r| **r == now);
                *changed.ok_or_else(|| CmdError::Failed("the rule has changed since, or was deleted, so it can't be put back".into()))? = was;
            }
        }
        self.set_rules(rules)?;
        Ok(serde_json::json!({ "undone": "rule", "name": name }))
    }

    /// Tell the sync which headers the rules look at by name (gap 24), for the list's entries to
    /// keep so the rules can test them as mail arrives: when they're no longer `before`, ahead
    /// of anything queued so accounts sync with them.
    pub(crate) fn keep_rule_headers(&mut self, before: &[String]) {
        let names = rule_header_names(&self.rules);
        if names == before {
            return;
        }
        self.jobs.retain(|j| !matches!(j, Job::KeepHeaders { .. }));
        self.jobs.insert(0, Job::KeepHeaders { names });
    }

    /// `msgs` with the headers `rules` look at by name read from their sources kept here, where
    /// their entries weren't read for one (mail that came before a rule asked for it, gap 24); a
    /// message not downloaded stays as it is, those headers not known. No more than
    /// [`RUN_NOW_SOURCES`] are read: how many more there were to read, left as they are.
    fn with_rule_headers(&self, rules: &[Rule], msgs: Vec<SharedSummary>) -> (Vec<SharedSummary>, usize) {
        let names = rule_header_names(rules);
        let Some(store) = self.store.as_ref().filter(|_| !names.is_empty()) else { return (msgs, 0) };
        let (mut read, mut past) = (0usize, 0usize);
        let msgs = msgs
            .into_iter()
            .map(|m| {
                if names.iter().all(|n| m.header_read(n)) {
                    return m;
                }
                if read >= RUN_NOW_SOURCES {
                    past += usize::from(store.has_body(&m.key));
                    return m;
                }
                let Some(raw) = store.read_body(&m.key) else { return m };
                read += 1;
                let mut kept = (*m).clone();
                mime::keep_headers(&mut kept, &raw, &names);
                SharedSummary::new(kept)
            })
            .collect();
        (msgs, past)
    }

    /// Whether `rules` can take the place of the rules here: at most 500, each named, each
    /// category they file mail under in the list, and the rules here read (not saved over).
    fn check_rules(&self, rules: &[Rule]) -> Result<(), CmdError> {
        let new: Vec<&Rule> = rules.iter().filter(|r| !self.rules.contains(r)).collect();
        self.agent_rules_ok(&new)?;
        if rules.len() > 500 {
            return Err(CmdError::Params("at most 500 rules".into()));
        }
        for r in rules {
            if r.name.trim().is_empty() {
                return Err(CmdError::Params("every rule needs a name".into()));
            }
            // Past the limits (a hostile file or answer): one that looks at nothing, or for an
            // empty text, never matches and is kept, as rules were before they combined.
            if let Some(why) = r.filter.past_limits() {
                return Err(CmdError::Params(format!("rule {}: {why}", r.name)));
            }
            if !self.feeds_take_rule(r) {
                return Err(CmdError::Params(FEED_RULES.into()));
            }
            for a in &r.actions {
                if let RuleAction::Categorize(c) = a
                    && self.category(c).is_none()
                {
                    return Err(CmdError::Params(format!("rule {}: no category called {c}", r.name)));
                }
            }
        }
        // Each header a rule looks at by name is kept on every message's entry: only so many.
        let headers: BTreeSet<String> = rules.iter().flat_map(|r| r.filter.header_names()).collect();
        if headers.len() > KEPT_HEADER_NAMES {
            return Err(CmdError::Params(format!("the rules look at more than {KEPT_HEADER_NAMES} headers by name")));
        }
        if self.docs_unread.contains(RULES_DOC) {
            return Err(CmdError::Failed("Your rules couldn't be read, so they aren't saved over".into()));
        }
        Ok(())
    }

    /// The rules [`Session::rules_file`] writes: all of them; for an AI agent, those that reach
    /// no account kept from agents (found in the seventh review: theirs went to the agent's
    /// file, with their addresses).
    pub fn rules_exported(&self) -> Vec<&Rule> {
        self.rules.iter().filter(|r| self.agent_sees_rule(r)).collect()
    }

    /// The rules as a file to keep or take to another computer (Outlook's Export Rules): each
    /// rule's account named by its address, which another computer knows it by.
    pub fn rules_file(&self) -> Result<Vec<u8>, CmdError> {
        let exported = self.rules_exported();
        let rules: Vec<serde_json::Value> = exported
            .iter()
            .map(|r| {
                let mut v = serde_json::to_value(r).unwrap_or_default();
                if let (Some(id), Some(o)) = (&r.account, v.as_object_mut()) {
                    // One of an account gone comes in elsewhere turned off, as one of an account
                    // that computer hasn't: with none said, it'd be for every account's mail.
                    let email = self.account(id).map_or_else(|| id.clone(), |a| a.config.email.clone());
                    o.insert("account".into(), serde_json::Value::Null);
                    o.insert("accountEmail".into(), serde_json::Value::String(email));
                }
                v
            })
            .collect();
        // The categories the rules file mail under, with their keywords: another computer
        // makes a missing one with the same keyword, so both mark mail the same way.
        let used: Vec<&mailcraft_model::organize::Category> = self
            .prefs
            .categories
            .iter()
            .filter(|c| exported.iter().flat_map(|r| &r.actions).any(|a| matches!(a, RuleAction::Categorize(n) if n.eq_ignore_ascii_case(&c.name))))
            .collect();
        let doc = serde_json::json!({ "mailcraftRules": 1, "rules": rules, "categories": used });
        serde_json::to_vec_pretty(&doc).map_err(|e| CmdError::Failed(e.to_string()))
    }

    /// Add the rules in a file made by [`Session::rules_file`] (Outlook's Import Rules) after
    /// those here, or in place of them (`replace`). A rule for an account this computer doesn't
    /// have comes in turned off; a category one files mail under is made when it's missing; a
    /// rule already here (the same in every part) isn't added twice. What came in, and how many
    /// were turned off.
    pub fn import_rules(&mut self, bytes: &[u8], replace: bool) -> CmdResult {
        let (read, known) = self.rules_in_file(bytes)?;
        let mut rules = if replace { Vec::new() } else { self.rules.clone() };
        let (mut added, mut off) = (0usize, 0usize);
        // The categories the rules read file mail under (those already here among them too).
        let mut wanted: Vec<String> = Vec::new();
        for (rule, turned_off) in read {
            off += usize::from(turned_off);
            wanted.extend(rule.actions.iter().filter_map(|a| if let RuleAction::Categorize(c) = a { Some(c.clone()) } else { None }));
            if !rules.contains(&rule) {
                rules.push(rule);
                added += 1;
            }
        }
        // Every rule read: the categories they file mail under are made, and taken back when
        // the rules are refused all the same (too many, the rules here unread), so a failed
        // import leaves nothing behind. Made ones only go on the end of the list.
        let had = self.prefs.categories.len();
        let made = self.make_categories(&wanted, &known).and_then(|()| self.check_rules(&rules));
        if let Err(e) = made {
            self.prefs.categories.truncate(had);
            return Err(e);
        }
        self.set_rules(rules)?;
        Ok(serde_json::json!({ "added": added, "turnedOff": off, "rules": self.rules.len() }))
    }

    /// The rules in a file made by [`Session::rules_file`] as [`Session::import_rules`] takes
    /// them, each with whether it comes in turned off for want of its account (it's that
    /// account's only), and the categories the file names.
    pub fn rules_in_file(&self, bytes: &[u8]) -> Result<(Vec<(Rule, bool)>, Vec<mailcraft_model::organize::Category>), CmdError> {
        if bytes.len() > 4 << 20 {
            return Err(CmdError::Failed("that file is too big for a rules file".into()));
        }
        // A file saved again by an editor may start with a byte order mark.
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let doc: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| CmdError::Failed("not a MailCraft rules file".into()))?;
        let list = match (doc.get("mailcraftRules"), doc.get("rules").and_then(serde_json::Value::as_array)) {
            (Some(_), Some(list)) => list.clone(),
            _ => return Err(CmdError::Failed("not a MailCraft rules file".into())),
        };
        let known = doc.get("categories").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        let mut out = Vec::new();
        for (i, v) in list.into_iter().take(500).enumerate() {
            let email = v.get("accountEmail").and_then(serde_json::Value::as_str).map(str::to_string);
            let mut rule: Rule =
                serde_json::from_value(v).map_err(|e| CmdError::Failed(format!("not a MailCraft rules file: rule {}: {e}", i + 1)))?;
            rule.account = None;
            let mut turned_off = false;
            if let Some(email) = email.filter(|e| !e.is_empty()) {
                // Its mail account's, not calendars and contacts at that address (issue #366).
                match self.accounts.iter().find(|a| !a.config.is_calendar_only() && a.config.email.eq_ignore_ascii_case(&email)) {
                    Some(a) => rule.account = Some(a.config.id.clone()),
                    // Kept for that account only: off until it's chosen again.
                    None => {
                        // (The feeds', with none followed here: never for the mail instead.)
                        if email == mailcraft_model::feed::FEEDS_ACCOUNT || crate::is_feeds_id(&email) {
                            rule.account = Some(self.feeds_account().map_or_else(|| "feeds-1".into(), str::to_string));
                        }
                        rule.enabled = false;
                        turned_off = true;
                    }
                }
            }
            out.push((rule, turned_off));
        }
        Ok((out, known))
    }

    /// Make the categories called `names` that aren't in the list: with the keyword and colour
    /// they have where rules came from (`known`), when that keyword is free here.
    fn make_categories(&mut self, names: &[String], known: &[mailcraft_model::organize::Category]) -> Result<(), CmdError> {
        for c in names {
            if self.category(c).is_some() {
                continue;
            }
            let made = known.iter().find(|k| k.name.eq_ignore_ascii_case(c)).and_then(|k| self.add_category(c, Some(k.color), Some(&k.keyword)).ok());
            if made.is_none() {
                self.add_category(c, None, None)?;
            }
        }
        Ok(())
    }

    /// Run the rules on messages: their actions become ordinary changes. Returns the keys the
    /// rules marked read or sent to Deleted Items or Junk (no need to announce those). A message
    /// in Sent has the rules for mail sent, any other the rest (issue #202).
    pub(crate) fn run_rules(&mut self, msgs: &[Summary]) -> Vec<MessageKey> {
        if self.rules.is_empty() {
            return Vec::new();
        }
        self.apply_rules(None, msgs).quiet
    }

    /// [`Session::run_rules`] with rule `only`, or those kept: the keys not to announce, how
    /// many of `msgs` a rule matched, and how many wait on MailCraft's AI's answer to a rule's
    /// question (`ai/rule_questions.rs`) before their rules can say.
    fn apply_rules<S: std::borrow::Borrow<Summary>>(&mut self, only: Option<Rule>, msgs: &[S]) -> RulesRan {
        let mut ran = RulesRan::default();
        let mut changes = Batch::default();
        let mut across: Vec<(String, String, Summary)> = Vec::new();
        let mut copying = Copying::default();
        // An AI agent's runs those it sees (found in the ninth review: every rule ran, those of
        // accounts kept from it, and moving mail to one, too).
        let rules = only.clone().map_or_else(|| self.rules.iter().filter(|r| self.agent_sees_rule(r)).cloned().collect(), |r| vec![r]);
        let (sending, arriving): (Vec<Rule>, Vec<Rule>) = rules.into_iter().partition(|r| r.sent);
        // A news feed's items have the rules made for them, not those for every account's mail.
        let feeds = self.feeds_account().map(str::to_string);
        let on_feeds: Vec<Rule> = arriving.iter().filter(|r| r.account.is_some() && r.account == feeds).cloned().collect();
        for m in msgs {
            let m: &Summary = m.borrow();
            // One waiting on MailCraft's AI for its rules is theirs till the answer comes.
            if self.rule_question_waits(&m.key) {
                ran.waiting += 1;
                continue;
            }
            let rules = if feeds.as_ref() == Some(&m.key.account) {
                &on_feeds
            } else if self.in_sent(m) {
                &sending
            } else {
                &arriving
            };
            let Some(actions) = self.rules_decide(rules, m, only.clone(), Vec::new()) else {
                ran.waiting += 1;
                continue;
            };
            if actions.is_empty() {
                continue;
            }
            ran.matched += 1;
            across.extend(self.act_on(&mut changes, &mut ran.quiet, &mut copying, m, actions));
        }
        self.rules_moved(changes, across, copying);
        ran
    }

    /// The rules run again on `m` once MailCraft's AI answered their question about it, with all
    /// it answered (`answers`): rule `only`, or those kept.
    pub(crate) fn rules_answered(&mut self, m: &Summary, only: Option<Rule>, answers: Vec<(String, bool)>) {
        let sent = self.in_sent(m);
        // A news feed's item has the rules made for the feeds, as when it came.
        let of_feed = self.feeds_account() == Some(m.key.account.as_str());
        let its = |r: &Rule| if of_feed { !r.sent && r.account.as_deref() == Some(m.key.account.as_str()) } else { r.sent == sent };
        let rules = only.clone().map_or_else(|| self.rules.clone(), |r| vec![r]);
        let rules: Vec<Rule> = rules.into_iter().filter(its).collect();
        let Some(actions) = self.rules_decide(&rules, m, only, answers) else { return };
        let mut changes = Batch::default();
        let mut copying = Copying::default();
        // Announced when it came: nothing to keep quiet now.
        let across = self.act_on(&mut changes, &mut Vec::new(), &mut copying, m, actions);
        self.rules_moved(changes, across.into_iter().collect(), copying);
    }

    /// What rules did to some mail made so: the changes, then the moves into other accounts'
    /// folders, then the copies (and the moves waiting for them).
    fn rules_moved(&mut self, changes: Batch, across: Vec<(String, String, Summary)>, copying: Copying) {
        self.apply_changes(changes);
        self.move_across(across);
        if let Some(f) = copying.no_folder {
            self.notice(format!("A rule couldn't copy mail into {}: the folder is gone.", mailcraft_model::utf7::decode(&f)), true);
        }
        if !copying.copies.is_empty() {
            self.rules_copy(copying.copies, copying.after);
        }
    }

    /// Whether `m` is in its account's Sent folder: the rules for mail sent are its.
    fn in_sent(&self, m: &Summary) -> bool {
        self.folder(&m.key.account, &m.key.folder).is_some_and(|f| f.role == FolderRole::Sent)
    }

    /// What rules do to message `m` (`actions`) added to `changes`, and it to `quiet` when it
    /// isn't to be announced (marked read, or sent to Deleted Items or Junk); its copies (and a
    /// move after them) to `copying`. A move into another account's folder, as Outlook's rules
    /// can, is given back for [`Session::move_across`]: the account and folder, and the message.
    fn act_on(
        &mut self,
        changes: &mut Batch,
        quiet: &mut Vec<MessageKey>,
        copying: &mut Copying,
        m: &Summary,
        actions: Vec<RuleAction>,
    ) -> Option<(String, String, Summary)> {
        if actions.is_empty() {
            return None;
        }
        let a = m.key.account.clone();
        let keys = vec![m.key.clone()];
        // Where it goes: a folder of its own account, or of another.
        let mut dest: Option<(String, String)> = None;
        let mut copy_to: Vec<(String, String)> = Vec::new();
        let mut lost = false;
        let own = |path: Option<String>| path.map(|p| (a.clone(), p));
        for act in actions {
            match act {
                RuleAction::MarkRead => {
                    changes.add(&a, Op::SetFlag { keys: keys.clone(), flag: Flag::Seen, on: true });
                    quiet.push(m.key.clone());
                }
                RuleAction::Flag => changes.add(&a, Op::SetFlag { keys: keys.clone(), flag: Flag::Flagged, on: true }),
                RuleAction::Pin => changes.add(&a, Op::SetKeyword { keys: keys.clone(), keyword: PINNED.into(), on: true }),
                RuleAction::Categorize(c) => {
                    if let Some(kw) = self.category(&c).map(|c| c.keyword.clone()) {
                        changes.add(&a, Op::SetKeyword { keys: keys.clone(), keyword: kw, on: true });
                    }
                }
                RuleAction::MoveTo(f) => dest = own(self.folder(&a, &f).map(|f| f.path.clone())).or(dest),
                // The folder of that role near it (in the online archive, the archive's bin).
                RuleAction::MoveToRole(r) => dest = own(self.role_folder_near(&a, &m.key.folder, r)).or(dest),
                RuleAction::Delete => dest = own(self.role_folder_near(&a, &m.key.folder, FolderRole::Trash)).or(dest),
                RuleAction::MoveToAccount { account, folder } => {
                    dest = self.folder(&account, &folder).map(|f| (f.account.clone(), f.path.clone())).or(dest);
                }
                // Not into the folder it's in already, nor twice into one.
                RuleAction::CopyTo { account, folder } => {
                    let Some(f) = self.folder(account.as_deref().unwrap_or(&a), &folder) else {
                        // Its folder is gone: said, and not moved or deleted without its copy.
                        lost = true;
                        copying.no_folder.get_or_insert(folder);
                        continue;
                    };
                    let place = (f.account.clone(), f.path.clone());
                    if place != (a.clone(), m.key.folder.clone()) && !copy_to.contains(&place) {
                        copy_to.push(place);
                    }
                }
            }
        }
        let copied = !copy_to.is_empty();
        if copied {
            copying.copies.push((m.key.clone(), copy_to));
        }
        // Moves last (`apply_changes`), so flags and categories are set on the message before
        // it leaves. Mail filed in a folder is still new mail (announced, as Outlook does);
        // mail a rule sends to Deleted Items or Junk isn't.
        let (to_account, to) = dest.filter(|_| !lost).filter(|(acc, to)| *acc != a || *to != m.key.folder)?;
        let role = self.folder(&to_account, &to).map(|f| f.role);
        if matches!(role, Some(FolderRole::Trash | FolderRole::Junk)) {
            quiet.push(m.key.clone());
        }
        // Copied as well: moved once its copies are made.
        if copied {
            copying.after.push((m.key.clone(), (to_account, to)));
            return None;
        }
        if to_account == a {
            changes.add(&a, Op::Move { keys, to });
            return None;
        }
        Some((to_account, to, m.clone()))
    }

    /// Mail rules move into another account's folder: a copy filed there with the flags the
    /// rules set, then deleted here once it's there (a message not downloaded yet goes when it
    /// is).
    fn move_across(&mut self, across: Vec<(String, String, Summary)>) {
        let mut by_folder: Vec<((String, String), Vec<SharedSummary>)> = Vec::new();
        for (account, folder, m) in across {
            let now = self.folder_state(&m.key.account, &m.key.folder).messages.iter().find(|x| x.key == m.key).cloned();
            let m = now.unwrap_or_else(|| SharedSummary::new(m));
            match by_folder.iter_mut().find(|(at, _)| *at == (account.clone(), folder.clone())) {
                Some((_, list)) => list.push(m),
                None => by_folder.push(((account, folder), vec![m])),
            }
        }
        for ((account, folder), mail) in by_folder {
            self.rule_moves_across(mail, &account, &folder);
        }
    }

    /// Run the rules (or one) now, on the list on screen or (`inbox`) on the mail already in the
    /// Inbox of the accounts they apply to (and in Sent, for the rules for mail sent), as
    /// Outlook's "run this rule now".
    pub fn run_rules_now(&mut self, only: Option<usize>, inbox: bool) -> CmdResult {
        // The one asked for runs even when it's turned off; the rules kept stay as they are.
        let rules = match only {
            Some(i) => vec![self.rules.get(i).cloned().map(|r| Rule { enabled: true, ..r }).ok_or_else(|| CmdError::Params(format!("no rule {i}")))?],
            // An AI agent's runs those it sees (found in the ninth review: every rule ran, those
            // of accounts kept from it, and moving mail to one, too).
            None => self.rules.iter().filter(|r| self.agent_sees_rule(r)).cloned().collect(),
        };
        if only.is_some() && rules.iter().any(|r| !self.agent_sees_rule(r)) {
            return Err(CmdError::Params("that rule is for an account kept from AI agents, or moves mail to one".into()));
        }
        let msgs: Vec<SharedSummary> = if inbox {
            let only_account = only.and(rules.first()).and_then(|r| r.account.clone());
            let roles: Vec<FolderRole> = [(FolderRole::Inbox, false), (FolderRole::Sent, true)]
                .into_iter()
                .filter(|(_, sent)| rules.iter().any(|r| r.sent == *sent))
                .map(|(role, _)| role)
                .collect();
            // The feeds' own rules: on what every feed has.
            let feeds = self.feeds_account().filter(|f| self.reaches(f) && rules.iter().any(|r| r.account.as_deref() == Some(*f)));
            let of_feeds = feeds.into_iter().flat_map(|a| self.feeds().iter().map(move |f| (a.to_string(), f.folder.clone())));
            let inboxes: Vec<(String, String)> = self
                .accounts
                .iter()
                .filter(|a| only_account.as_ref().is_none_or(|o| *o == a.config.id) && self.reaches(&a.config.id))
                .flat_map(|a| roles.iter().filter_map(|r| a.folder(*r).map(|f| (a.config.id.clone(), f.path.clone()))))
                .chain(of_feeds)
                .collect();
            self.folders_ready(&inboxes)?;
            inboxes
                .iter()
                .flat_map(|(a, f)| self.folder_state(a, f).messages.iter().filter(|m| !m.flags.deleted).cloned().collect::<Vec<_>>())
                .collect()
        } else {
            self.list.iter().filter(|m| self.reaches(&m.key.account)).cloned().collect()
        };
        let (msgs, unread) = self.with_rule_headers(&rules, msgs);
        let ran = self.apply_rules(only.and_then(|_| rules.into_iter().next()), &msgs);
        let n = ran.matched;
        let what = if n == 1 { "1 message".to_string() } else { format!("{n} messages") };
        let waiting = match ran.waiting {
            0 => String::new(),
            1 => "; 1 waits on MailCraft's AI".into(),
            w => format!("; {w} wait on MailCraft's AI"),
        };
        let unread_said = match unread {
            0 => String::new(),
            u => format!("; the headers of {u} more weren't read ({RUN_NOW_SOURCES} messages' at most)"),
        };
        self.notice(format!("Rules ran on the mail there now: {what} matched{waiting}{unread_said}"), false);
        Ok(serde_json::json!({ "matched": n, "waiting": ran.waiting, "headersUnread": unread }))
    }
}
