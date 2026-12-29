//! What an account moved to Microsoft Graph takes along ([`Session::use_graph`]): it starts again
//! from the server, and what only this computer has would go with its old data file (found in
//! GHSA-h8qq-2hj9-h9vg's thirty-first review: the drafts kept here did, and an account whose IMAP
//! won't open is one that has some). All of it is read before anything of the account goes, and
//! what can't be read refuses the move.

use mailcraft_model::pim::{PIM_DOC, Pim};
use mailcraft_store::{Store, StoreError};
use serde_json::Value;

use super::*;
use crate::session::changing::EDITED;

/// The account's worker's list of the drafts kept on this computer until they can go to its
/// server (`mailcraft-net`'s `KEPT_DRAFTS`): each `{id, folder, replaces?, …}`, its source the
/// store's ([`Store::kept_draft_raw`]). Taken as JSON, so what this doesn't know of it stays (one
/// held, never to be filed as it is, is held after).
const KEPT_DRAFTS: &str = "drafts-kept.json";
/// The list as a version before 0.39 kept it, each draft's source in it (`raw`).
const PENDING_DRAFTS: &str = "drafts-pending.json";
/// Says that list was moved into the new one, where it couldn't be removed: not read again.
const PENDING_MOVED: &str = "drafts-pending-moved.json";
/// A damaged list set aside: while it's there, a source no list names may be one of its drafts.
const SET_ASIDE: &str = "drafts-kept.json.bad";
/// The older list, set aside the same way: the drafts are in it.
const OLD_SET_ASIDE: &str = "drafts-pending.json.bad";
/// The largest list read, and the largest with the drafts in it: the worker's own limits
/// (`mailcraft-net`'s `KEPT_MAX` and `PENDING_MAX`). One larger refuses the move.
const KEPT_MAX: u64 = 16 << 20;
const PENDING_MAX: u64 = 256 << 20;

/// What goes along, read from the account as it was.
pub(super) struct Along {
    drafts: Drafts,
    /// Its events, contacts, tasks, notes and subscribed calendars kept on this computer alone.
    pim: Pim,
    /// The subjects changed here, by Message-ID, which its messages have on Graph too.
    subjects: Vec<Value>,
}

/// The drafts kept on this computer.
#[derive(Default)]
struct Drafts {
    list: Vec<Value>,
    old_list: Vec<Pending>,
    set_aside: Vec<(&'static str, Vec<u8>)>,
    /// Each source by the id the list has for it.
    sources: Vec<(u64, Vec<u8>)>,
}

/// One in [`PENDING_DRAFTS`]. Its source is numbers there, many times its size as JSON values.
#[derive(serde::Serialize, serde::Deserialize)]
struct Pending {
    folder: String,
    raw: Vec<u8>,
    #[serde(flatten)]
    rest: serde_json::Map<String, Value>,
}

impl Drafts {
    fn of(store: &Store, id: &str) -> Result<Drafts, StoreError> {
        let mut list: Vec<Value> = store.load_account_doc_at_most(id, KEPT_DRAFTS, KEPT_MAX)?;
        let moved = store.load_account_doc_bytes_at_most(id, PENDING_MOVED, KEPT_MAX)?.is_some();
        let mut old_list: Vec<Pending> = if moved { Vec::new() } else { store.load_account_doc_at_most(id, PENDING_DRAFTS, PENDING_MAX)? };
        // Asked for after the lists, which may be what's set aside.
        let mut set_aside = Vec::new();
        for (name, max) in [(SET_ASIDE, KEPT_MAX), (OLD_SET_ASIDE, PENDING_MAX)] {
            set_aside.extend(store.load_account_doc_bytes_at_most(id, name, max)?.map(|bytes| (name, bytes)));
        }
        let named: Vec<u64> = list.iter().filter_map(|d| d.get("id").and_then(Value::as_u64)).collect();
        let unnamed = if set_aside.iter().any(|(name, _)| *name == SET_ASIDE) { store.kept_draft_ids(id) } else { Vec::new() };
        let mut sources = Vec::new();
        for n in named.iter().copied().chain(unnamed.into_iter().filter(|n| !named.contains(n))) {
            // None there: its worker takes it off the list, as ever.
            if let Some(raw) = store.kept_draft_raw(id, n)? {
                sources.push((n, raw));
            }
        }
        // The copy each replaces was the old connection's, by a number another message may have
        // now; and Drafts may have another name.
        for d in list.iter_mut().filter_map(Value::as_object_mut) {
            d.remove("replaces");
            d.insert("folder".into(), DRAFTS.into());
        }
        for d in &mut old_list {
            d.rest.remove("replaces");
            d.folder = DRAFTS.into();
        }
        Ok(Drafts { list, old_list, set_aside, sources })
    }

    /// Kept again for account `id`, each whatever became of the others (found in the
    /// thirty-second review: one that couldn't be kept took the rest with it, as the worker takes
    /// out the sources no list names): the sources first, as a list names only those there are.
    /// How many drafts are lost, and why the last was; a damaged list of the older kind, whose
    /// drafts can't be told, counts as one.
    fn keep(mut self, store: &Store, id: &str) -> Option<(usize, StoreError)> {
        let mut lost: Option<(usize, StoreError)> = None;
        let mut try_for = |drafts: usize, kept: Result<(), StoreError>| {
            if let Err(e) = kept {
                lost = Some((lost.take().map_or(0, |(n, _)| n) + drafts, e));
                return false;
            }
            true
        };
        let id_of = |d: &Value| d.get("id").and_then(Value::as_u64);
        let (named, unnamed): (Vec<_>, Vec<_>) = self.sources.iter().partition(|(n, _)| self.list.iter().any(|d| id_of(d) == Some(*n)));
        let mut kept = |of: Vec<&(u64, Vec<u8>)>| -> Vec<u64> {
            of.into_iter().filter(|(n, raw)| try_for(1, store.kept_draft_add(id, *n, raw))).map(|(n, _)| *n).collect()
        };
        let (named, unnamed) = (kept(named), kept(unnamed));
        self.list.retain(|d| id_of(d).is_some_and(|n| named.contains(&n)));
        if !self.list.is_empty() {
            try_for(named.len(), store.save_account_doc(id, KEPT_DRAFTS, &self.list));
        }
        if !self.old_list.is_empty() {
            try_for(self.old_list.len(), store.save_account_doc(id, PENDING_DRAFTS, &self.old_list));
        }
        for (name, bytes) in &self.set_aside {
            try_for(if *name == SET_ASIDE { unnamed.len() } else { 1 }, store.save_account_doc_bytes(id, name, bytes));
        }
        lost.filter(|(n, _)| *n > 0)
    }
}

/// Where a draft goes before its account's folders are listed: the worker finds Drafts by it.
const DRAFTS: &str = "Drafts";

/// A Microsoft account's settings over IMAP, `c`, as they are over Microsoft Graph. Each is named,
/// so one added to an account is decided on here.
pub(super) fn on_graph(c: AccountConfig) -> AccountConfig {
    let AccountConfig {
        // Its id is given as it's added ([`Session::add_account`]), its colour after.
        id: _,
        color: _,
        name,
        account_name,
        email,
        // Help its mail service gives (the same service).
        provider_help,
        // Who signs in: the address, until the browser says who did.
        username: _,
        oauth_user: _,
        oauth: _,
        graph: _,
        // How its mail servers are reached and signed in to, and their certificates.
        imap: _,
        smtp: _,
        smtp_username: _,
        sign_in: _,
        smtp_sign_in: _,
        trusted_certificates: _,
        trusted_authorities: _,
        // The folder its IMAP server keeps the others in: Graph says where each is.
        root_folder: _,
        // Other kinds of account's ([`Session::can_use_graph`]).
        jmap: _,
        ews: _,
        user_agent: _,
        pop: _,
        pop_delete: _,
        pop_keep_days: _,
        pop_delete_with_trash: _,
        // Graph gives the mailbox's own calendar and contacts, and no server is asked beside it.
        dav: _,
        // The news feeds' own account, never a Microsoft one.
        feeds: _,
        // What it writes with: its signatures with their look and pictures, its other addresses.
        signatures,
        signature_new,
        signature_reply,
        signature,
        signature_html,
        signature_code,
        identities,
        read_receipt,
        details,
        org_signature,
        shared_mailboxes,
        // Whether anything of it is kept on this computer, and when it looks for mail.
        online_only,
        check_every,
        check_by_hand,
    } = c;
    AccountConfig {
        name,
        account_name,
        email,
        provider_help,
        oauth: Some("microsoft".into()),
        graph: Some(mailcraft_model::GRAPH_URL.to_string()),
        signatures,
        signature_new,
        signature_reply,
        signature,
        signature_html,
        signature_code,
        identities,
        read_receipt,
        details,
        org_signature,
        shared_mailboxes,
        online_only,
        check_every,
        check_by_hand,
        ..Default::default()
    }
}

impl Session {
    /// What account `id` takes along, read, nothing changed.
    pub(super) fn taken_along(&self, id: &str) -> Result<Along, CmdError> {
        let unread = |what: &str, e: &dyn std::fmt::Display| {
            CmdError::Failed(format!("{what} of this account couldn't be read, and would be lost: it stays as it is ({e})"))
        };
        if self.pim_unread.contains(id) {
            return Err(unread("The calendar and contacts", &PIM_DOC));
        }
        let mut pim = self.pim.get(id).cloned().unwrap_or_default();
        pim.leave_server();
        let Some(store) = &self.store else { return Ok(Along { drafts: Drafts::default(), pim, subjects: Vec::new() }) };
        // Its certificates and keys are in memory, as they were read: read now as they're kept.
        for doc in [SMIME_DOC, PGP_DOC] {
            store.load_account_doc_bytes(id, doc).map_err(|e| unread("The certificates and keys", &e))?;
        }
        let mut subjects: Vec<Value> = store.load_account_doc(id, EDITED).map_err(|e| unread("The subjects changed here", &e))?;
        // Not those kept by a message's number, which Graph gives anew.
        subjects.retain(|e| e.get("message").and_then(Value::as_str).is_some_and(|m| !m.starts_with(char::from(0))));
        // Its Outbox isn't read here: it's staged apart ([`Session::stage_graph_outbox`]).
        Ok(Along { drafts: Drafts::of(store, id).map_err(|e| unread("The drafts kept on this computer", &e))?, pim, subjects })
    }

    /// [`Session::taken_along`]'s for account `id`, started again.
    pub(super) fn bring_along(&mut self, id: &str, along: Along) {
        *self.pim_mut(id) = along.pim;
        self.after_pim_change(id, false);
        let Some(store) = self.store.clone() else { return };
        if !along.subjects.is_empty()
            && let Err(e) = store.save_account_doc(id, EDITED, &along.subjects)
        {
            log::warn!("{EDITED}: {e}");
        }
        if let Some((lost, e)) = along.drafts.keep(&store, id) {
            let drafts = if lost == 1 { "draft" } else { "drafts" };
            self.notice(format!("{lost} {drafts} kept on this computer couldn't be kept, and can't be brought back: {e}"), true);
        }
    }

    /// The drafts of account `id` still to be handed to the network layer replace nothing: the
    /// copy each was to replace has the old server's number, and they're kept for the account
    /// as it is after.
    pub(super) fn replace_no_old_copies(&mut self, id: &str) {
        for job in &mut self.jobs {
            match job {
                Job::SaveDraft { account, replaces, .. } | Job::KeepDraft { account, replaces, .. } if account == id => *replaces = None,
                Job::SealDraft { account, replaces, .. } | Job::Pgp { account, work: mailcraft_model::PgpWork::SealDraft { replaces, .. } }
                    if account.id == id =>
                {
                    *replaces = None
                }
                _ => {}
            }
        }
    }

    /// A message closed while its draft was on its way to the server: saved again, from the
    /// account as it is now, as the same draft. One that can't be is open again, saying why.
    pub(super) fn save_closed_again(&mut self, c: Compose) {
        let open = self.compose.replace(Compose { draft: None, source: None, unlisted: false, saves: 0, saved_as: None, ..c });
        match self.save_draft_as(true) {
            Ok(_) => self.let_go_saved(),
            Err(e) => {
                if let Some(c) = self.compose.take() {
                    self.composes.push(Compose { window: true, on_its_way: None, made: None, ..c });
                }
                self.notice(e.to_string(), true);
            }
        }
        self.compose = open;
    }
}

#[cfg(test)]
mod tests;

/// Where account `id`'s Outbox waits while it moves to Microsoft Graph: an account folder of a
/// name no account is given (accounts are `a` and a number), kept until the Outbox is back.
pub(super) fn outbox_stage(id: &str) -> String {
    format!("{id}+to-graph")
}

impl Session {
    /// Account `id`'s Outbox copied apart, every message whole (one whose body is missing, or
    /// whose delivery's outcome couldn't be written, refuses the move) and without its Sent
    /// folder (Graph files the copy sent, in its own Sent Items). The account is as it was.
    pub(super) fn stage_graph_outbox(store: &Store, id: &str) -> Result<(), StoreError> {
        let stage = outbox_stage(id);
        let staged = (|| {
            store.stage_outbox(id, &stage)?;
            for (mut item, raw) in store.outbox_whole(&stage)? {
                if item.sent_folder.take().is_some() {
                    store.outbox_add(&stage, &item, &raw)?;
                }
            }
            Ok(())
        })();
        if staged.is_err() {
            let _ = store.delete_account(&stage);
        }
        staged
    }

    /// Account `id`'s Outbox, staged as it moved, put back in its place and the staged copy let
    /// go. One that can't be stays staged, for the next start to put back: nothing queued is lost.
    pub(super) fn unstage_graph_outbox(&mut self, id: &str) {
        let Some(store) = self.store.clone() else { return };
        let stage = outbox_stage(id);
        if !store.has_account_files(&stage) {
            return;
        }
        match store.stage_outbox(&stage, id) {
            Ok(()) => {
                if let Err(e) = store.delete_account(&stage) {
                    log::warn!("the Outbox staged for the move to Microsoft Graph couldn't be let go: {e}");
                }
            }
            Err(e) => self.notice(
                format!("the messages waiting in the Outbox couldn't be put back yet, and are kept aside until MailCraft starts again: {e}"),
                true,
            ),
        }
        self.after_outbox_change();
    }

    /// At start: an Outbox staged by a move to Microsoft Graph that ended part way. The move
    /// committed (the account is on Graph): it's put back. It didn't: the account kept its own,
    /// and the copy goes.
    pub(crate) fn recover_graph_moves(&mut self) {
        let Some(store) = self.store.clone() else { return };
        let ids: Vec<(String, bool)> = self.accounts.iter().map(|a| (a.config.id.clone(), a.config.graph.is_some())).collect();
        for (id, on_graph) in ids {
            let stage = outbox_stage(&id);
            if !store.has_account_files(&stage) {
                continue;
            }
            if on_graph {
                self.unstage_graph_outbox(&id);
            } else if let Err(e) = store.delete_account(&stage) {
                log::warn!("an Outbox staged for a move to Microsoft Graph that didn't happen couldn't be let go: {e}");
            }
        }
    }
}
