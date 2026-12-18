//! Helpers started and ended: the calls of `delegate` queued, each helper started as places free
//! up, and its answer given back to the call that started it.

use super::*;

impl Session {
    /// The helpers queued started, as many as may run at once; those that ended given back.
    pub(in crate::session::ai::assistant) fn helpers_pump(&mut self) {}

    /// Chat `id`, if it's a helper whose run is over: its answer given back to its parent.
    pub(in crate::session::ai::assistant) fn helper_check(&mut self, _id: &str) {}

    /// Call `call` of chat `parent` stopped before its helper finished: the helper stopped too,
    /// or never started.
    pub(in crate::session::ai::assistant) fn helper_stopped(&mut self, _parent: &str, _call: &str) {}
}
