//! A send whose outcome isn't known (fork issue 191): a loop's message left the Outbox with no
//! word of it and no copy in Sent, so the loop asks the person (`triggers::UNKNOWN`). Until
//! that's reconciled nothing more is written for it: the agent's tools are refused on a loop
//! that waits for the person (the state machine's), the loop can't be reopened, and a chat it
//! belongs to isn't asked again. `loop.checkSend` reconciles it: it looks in Sent again, and
//! where no copy is found takes the person's word. It went: the loop waits for a reply. It
//! didn't: the send is forgotten (what it used of the approval and the limits given back) and
//! the loop goes back to work.

use serde_json::{Value, json};

use super::approving::forget_send;
use super::open::brief;
use super::triggers::UNKNOWN;
use super::{CreatedBy, EventKind, LoopEvent, LoopItem, LoopState, PersonAct, Trigger, WakeCause};
use crate::{Chat, CmdError, CmdResult, Session, p};

/// What a loop's history says of a message whose copy was found in Sent when looked for again.
pub(super) const FOUND_IN_SENT: &str = "its copy was found in Sent";
/// What it says of one the person said went.
pub(super) const SAID_SENT: &str = "you said it went";
/// Why a loop isn't reopened, or its chat asked again, while its send is unsettled.
pub(crate) const CHECK_FIRST: &str = "it isn't known whether its message went: check its sending status first";

/// Whether it isn't known if `l`'s last message went.
pub fn send_unsettled(l: &LoopItem) -> bool {
    matches!(&l.state, LoopState::Escalated { why } if why == UNKNOWN)
}

impl Session {
    /// The loop chat `chat` works for, or started, whose last message may or may not have gone
    /// (none before the loops' file is read): while there's one, the chat's model isn't asked
    /// again, so nothing is sent twice.
    pub fn loop_unsettled_of(&self, chat: &Chat) -> Option<&LoopItem> {
        let theirs = |l: &&LoopItem| {
            chat.loop_id.as_deref() == Some(l.id.as_str())
                || l.chats.iter().any(|c| *c == chat.id)
                || matches!(&l.created_by, CreatedBy::Chat { id } if *id == chat.id)
        };
        self.loops.items.iter().filter(|l| send_unsettled(l)).find(theirs)
    }

    /// `loop.checkSend`: whether loop `loop`'s unsettled message went, looked for again in the
    /// account's Sent; with `went`, the person's word where no copy is found. Refused for a loop
    /// with nothing unsettled.
    pub(crate) fn loop_check_send(&mut self, v: &Value) -> CmdResult {
        let id = p::req_str(v, "loop")?.to_string();
        let went = match v.get("went") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => return Err(CmdError::Params("`went`: true or false".into())),
        };
        let item = self.loop_item(&id)?;
        if !send_unsettled(&item) {
            return Err(CmdError::Disabled("no message of the loop's is unsettled".into()));
        }
        self.loops_writable()?;
        let send = item.sends.last().cloned();
        let found = send.as_ref().is_some_and(|s| !s.message_id.is_empty() && self.loop_copy_in_sent(&item.account, &s.message_id));
        let now = self.clock.now;
        if found || went == Some(true) {
            let text = if found { FOUND_IN_SENT } else { SAID_SENT };
            let after = self.loop_update(&id, |l| {
                l.state = LoopState::Sent;
                l.noted(LoopEvent { at: now, kind: EventKind::Sent, text: text.into(), ..LoopEvent::default() });
            })?;
            return Ok(json!({"loop": brief(&after), "went": true, "found": found}));
        }
        if went == Some(false) {
            // It never went: it counts against nothing, and the loop works on.
            if let Some(send) = &send {
                self.loop_update(&id, |l| forget_send(l, send))?;
            }
            let step = self.loop_trigger(&id, Trigger::Person(PersonAct::Reopen), WakeCause::Reopened, Vec::new())?;
            return Ok(json!({"loop": brief(&step.item), "went": false, "found": false}));
        }
        Ok(json!({"loop": brief(&item), "went": Value::Null, "found": false}))
    }
}
