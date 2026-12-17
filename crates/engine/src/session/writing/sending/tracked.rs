//! The session: a message sent for an open loop (`crate::loops`), written out and sent as the
//! person's are, through the Outbox, but never opened in the window and never held by the checks
//! before sending (the loop's gate weighed those). Its Message-ID is chosen here and given back,
//! for the loop to know its replies and delivery reports by.

use super::*;

/// How a tracked message went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tracked {
    /// Its Message-ID, as summaries keep them (without angle brackets).
    pub(crate) message_id: String,
    /// The addresses it goes to (the envelope's).
    pub(crate) recipients: Vec<String>,
    /// Held in the Outbox until then; `None`: handed to the network layer, or filed at once.
    pub(crate) held_until: Option<i64>,
    /// Filed in Sent at once, with no server to send through (the sample mailbox).
    pub(crate) local: bool,
}

impl Session {
    /// `c` sent as [`Session::send_written`] sends the person's, with no checks before sending
    /// and nothing signed or encrypted: its time to go is its own (`send_after`), or now.
    pub(crate) fn send_tracked(&mut self, c: &Compose) -> Result<Tracked, CmdError> {
        // Signing or encrypting goes on elsewhere and comes back later: the loop would lose it.
        if c.sign || c.encrypt {
            return Err(CmdError::Failed("a loop's message is neither signed nor encrypted".into()));
        }
        self.can_send(&c.account)?;
        let mut d = self.draft_of(c, false)?;
        // The organisation's disclaimer, as the person's messages have it (issue #245).
        if let Some(email) = self.account(&c.account).map(|a| a.config.email.clone()) {
            self.add_disclaimer(&email, &mut d);
        }
        if no_recipient(&d) {
            return Err(CmdError::Params("add at least one recipient".into()));
        }
        let email = self.account(&c.account).map(|a| a.config.sender(&c.from).email).unwrap_or_default();
        let mid = mime::new_message_id(&email, self.clock.now, self.random());
        let (raw, from, mid) = self.compose_bytes_as(c, &d, mid)?;
        let raw = self.with_autocrypt(&c.account, raw);
        let recipients = d.recipients();
        let done = self.deliver(c, raw, from, recipients.clone())?;
        Ok(Tracked {
            message_id: mailcraft_model::thread::norm_id(&mid),
            recipients,
            held_until: done.get("sendAfter").and_then(serde_json::Value::as_i64),
            local: done.get("local").and_then(serde_json::Value::as_bool).unwrap_or(false),
        })
    }

    /// `c` as it would be sent, and what the checks before sending find in it.
    pub(crate) fn tracked_draft(&mut self, c: &Compose) -> Result<(mime::Draft, Vec<SendCheck>), CmdError> {
        let d = self.draft_of(c, false)?;
        let checks = self.send_checks(c, &d);
        Ok((d, checks))
    }

    /// Tracked message `id` taken back out of `account`'s Outbox before it goes: not watched for
    /// a reply, the flag it owed what it answers dropped. Refused once it's on its way.
    pub(crate) fn unsend_tracked(&mut self, account: &str, id: u64) -> Result<(), CmdError> {
        if self.flushed.contains(&id) {
            return Err(CmdError::Disabled("it's already on its way".into()));
        }
        let store = self.store.clone().ok_or_else(|| CmdError::Failed("no mail cache".into()))?;
        let raw = store.outbox_raw(account, id).ok_or_else(|| CmdError::Disabled("it isn't in the Outbox any more".into()))?;
        store.outbox_remove(account, id).map_err(|e| CmdError::Failed(format!("it couldn't be taken out of the Outbox: {e}")))?;
        self.take_watch(&mime::written_message_id(&raw));
        if self.pending_marks.remove(&id).is_some() {
            self.save_pending_marks();
        }
        self.after_outbox_change();
        Ok(())
    }
}
