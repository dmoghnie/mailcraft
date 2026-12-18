//! What a helper proposes goes to the person through its parent: moved into the parent's chat
//! under the `delegate` call that started it, where it's approved, declined, always allowed and
//! undone as a script's proposals are.

use super::*;

impl Session {
    /// The changes helper chat `chat` proposed from run `start` on, moved into its parent.
    pub(in crate::session::ai::assistant) fn helper_lift(&mut self, _chat: &mut Chat, _start: usize) {}
}
