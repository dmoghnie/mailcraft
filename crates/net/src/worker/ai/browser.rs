//! One bounded queue per script. The owning thread closes its page when the run ends.
use super::*;
use mailcraft_model::job::BrowserTarget;
use mailcraft_model::job::{BrowserAction, BrowserResult};
use std::sync::{atomic::AtomicBool, mpsc::SyncSender};

pub(super) struct Call {
    id: u64,
    action: BrowserAction,
    deadline: Instant,
    keep_open: bool,
}
impl Call {
    pub(super) fn new(id: u64, action: BrowserAction, remaining_ms: u64, keep_open: bool) -> Self {
        Self { id, action, keep_open, deadline: Instant::now() + Duration::from_millis(remaining_ms.min(120_000)) }
    }
}
// The pane and script each issue their next call only after their own reply. Keep
// one FIFO place for each producer so a queued frame cannot reject a handoff.
#[derive(Default)]
struct Pending {
    pane: AtomicBool,
    script: AtomicBool,
}
impl Pending {
    fn place(&self, call: &Call) -> &AtomicBool {
        if matches!(call.action, BrowserAction::Pane { .. }) { &self.pane } else { &self.script }
    }
}
struct Inbox {
    send: SyncSender<Call>,
    pending: Arc<Pending>,
}
impl Inbox {
    fn new() -> (Self, mpsc::Receiver<Call>) {
        let (send, recv) = mpsc::sync_channel(2);
        (Self { send, pending: Arc::default() }, recv)
    }
    fn submit(&self, call: Call) -> std::result::Result<(), &'static str> {
        let place = self.pending.place(&call);
        if place.swap(true, Ordering::AcqRel) {
            return Err("this browser caller already has a queued action");
        }
        self.send.try_send(call).map_err(|_| {
            place.store(false, Ordering::Release);
            BrowserResult::SESSION_CLOSED
        })
    }
}

struct Slot {
    inbox: Inbox,
    endpoint: BrowserTarget,
    blocked: mailcraft_model::job::BrowserNetworkPolicy,
    stop: Arc<crate::ai::Stop>,
}
impl Drop for Slot {
    fn drop(&mut self) {
        // Dropping the sender wakes an idle worker. A worker waiting on Chromium needs
        // its socket interrupted too, so cancelling ends the page without waiting for I/O.
        self.stop.stop();
    }
}

#[derive(Default)]
pub(in crate::worker) struct BrowserWorkers {
    slots: Arc<Mutex<HashMap<u64, Slot>>>,
}
impl BrowserWorkers {
    pub(super) fn close(&self, run: u64) {
        lock(&self.slots).remove(&run);
    }
    pub(super) fn submit(&self, sink: &Sink, run: u64, endpoint: BrowserTarget, blocked: mailcraft_model::job::BrowserNetworkPolicy, call: Call) {
        let id = call.id;
        let fail = |message: &str| sink.emit(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Err(message.into())) } });
        let mut slots = lock(&self.slots);
        if let Some(slot) = slots.get(&run) {
            if slot.endpoint != endpoint || slot.blocked != blocked {
                slots.remove(&run);
                fail("browser settings changed during the run");
                return;
            }
            if let Err(message) = slot.inbox.submit(call) {
                fail(message);
            }
            return;
        }
        if slots.len() >= mailcraft_model::job::BROWSER_RUNS_MOST {
            fail(BrowserResult::AT_CAPACITY);
            return;
        }
        let (inbox, recv) = Inbox::new();
        let pending = inbox.pending.clone();
        if let Err(message) = inbox.submit(call) {
            fail(message);
            return;
        }
        let stop = Arc::new(crate::ai::Stop::default());
        slots.insert(run, Slot { inbox, endpoint: endpoint.clone(), blocked: blocked.clone(), stop: stop.clone() });
        let registry = Arc::downgrade(&self.slots);
        let events = sink.clone();
        if spawn("script-browser", move || {
            let mut browser = crate::http::browser::run::BrowserRun::stoppable(endpoint, blocked, (*stop).clone());
            // A foreground pane can remain attached while its chat is in the background.
            // Its owner drops the sender when that chat, permission, or the app closes.
            while let Some(call) = if browser.is_kept_open() { recv.recv().ok() } else { recv.recv_timeout(Duration::from_secs(120)).ok() } {
                pending.place(&call).store(false, Ordering::Release);
                if call.keep_open {
                    browser.keep_open();
                }
                let result = browser.perform(&call.action, call.deadline);
                let disconnected = matches!(result, Err(crate::NetError::Closed(_)));
                let failed = disconnected || (result.is_err() && !browser.is_kept_open());
                let result = result.map_err(|e| if disconnected { BrowserResult::SESSION_CLOSED.to_owned() } else { e.to_string() });
                // An arbitrary evaluate() result must never be interpreted as a control message.
                let handoff =
                    matches!(call.action, BrowserAction::Navigate { .. } | BrowserAction::CheckVerification {} | BrowserAction::RequestHandoff {})
                        && result.as_ref().is_ok_and(|value| value.as_bool() == Some(true));
                if handoff {
                    browser.keep_open();
                    events.emit(Event::Ai { done: AiDone::BrowserHandoff { id: call.id } });
                } else {
                    events.emit(Event::Ai { done: AiDone::Browser { id: call.id, result: BrowserResult(result) } });
                }
                if failed {
                    break;
                }
            }
            if let Some(slots) = registry.upgrade() {
                let mut slots = lock(&slots);
                if slots.get(&run).is_some_and(|s| Arc::ptr_eq(&s.stop, &stop)) {
                    slots.remove(&run);
                }
            }
            // A frame or script call may have been accepted just before a disconnect
            // or idle timeout. Settle every waiter after unregistering this worker.
            for call in recv.try_iter() {
                events
                    .emit(Event::Ai { done: AiDone::Browser { id: call.id, result: BrowserResult(Err(BrowserResult::SESSION_CLOSED.to_owned())) } });
            }
        })
        .is_err()
        {
            slots.remove(&run);
            fail("could not start the browser worker");
        }
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    use mailcraft_model::job::BrowserPaneAction;

    #[test]
    fn pending_frames_leave_a_place_for_script_handoff_and_keep_arrival_order() {
        let frame = |id| Call::new(id, BrowserAction::Pane { input: BrowserPaneAction::Frame }, 3000, true);
        let script = |id| Call::new(id, BrowserAction::RequestHandoff {}, 3000, false);
        let (inbox, recv) = Inbox::new();
        inbox.submit(frame(1)).unwrap();
        for id in 2..32 {
            assert!(inbox.submit(frame(id)).is_err());
        }
        inbox.submit(script(32)).unwrap();
        let first = recv.try_recv().unwrap();
        assert_eq!(first.id, 1);
        inbox.pending.place(&first).store(false, Ordering::Release);
        inbox.submit(frame(33)).unwrap();
        assert_eq!(recv.try_recv().unwrap().id, 32);
        assert_eq!(recv.try_recv().unwrap().id, 33);
    }
}
