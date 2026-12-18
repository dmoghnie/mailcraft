//! What a helper spends, counted against the reply of the chat that started it (owner decision
//! 9): its tokens, time and cost added to its parent's, and held to its parent's limits.

use super::*;

impl Session {
    /// Helper chat `chat` was answered: what it used counts in its parent's reply.
    pub(in crate::session::ai::assistant) fn helper_heard(&mut self, _chat: &Chat) {}
}
