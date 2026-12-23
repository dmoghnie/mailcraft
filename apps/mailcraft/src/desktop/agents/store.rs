//! A bounded worker forwards desktop requests to the local database helper.
use super::{ControlRequest, reply};
#[cfg(unix)]
use mailcraft_agent_store::unix_worker::Client;
#[cfg(windows)]
use mailcraft_agent_store::windows_transport::Client;
use serde_json::Value;
use std::io;
use std::net::Shutdown;
#[cfg(windows)]
use std::net::TcpStream as Channel;
#[cfg(unix)]
use std::os::unix::net::UnixStream as Channel;
use std::path::{Path, PathBuf};

#[cfg(unix)]
const STORE_UNAVAILABLE: &str =
    "Agent storage could not open. Check free disk space and write access to the data and temporary folders, then restart MailCraft.";
#[cfg(windows)]
const STORE_UNAVAILABLE: &str = "Agent storage could not open. Check the installation and data folder.";
/// The store answered a request with an error: it was there, and said no.
const STORE_REFUSED: &str = "The storage request failed. Check the credential, arguments and quota.";
use mailcraft_net::worker::VectorsError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

enum Notice {
    Event(i64),
    Message(i64),
    Channel {
        channel: i64,
        message: i64,
    },
    /// It didn't open: why, when its helper said, and when the backup beside it that it can
    /// carry on from was made (none: there's none to offer, or its helper didn't say that its
    /// files can't be used here).
    Unavailable(Option<mailcraft_ui_egui::AgentStoreRefusal>, Option<i64>),
    /// Its helper hasn't answered yet as it starts, and is still waited for. (The Windows
    /// helper's first answer has its own, fixed wait.)
    #[cfg_attr(windows, allow(dead_code))]
    Starting,
    /// It opened; `true` when the window had been told it didn't, or was slow to: an offer of
    /// its backup still up is withdrawn.
    Opened(bool),
    /// The backup offered for it isn't the one beside it any more: when that one was made, or
    /// that there is none.
    BackupNow(Option<i64>),
    /// It carried on from its backup, made then (Unix seconds); the folder there before was set
    /// aside (`true`).
    CarriedOn(Option<i64>, bool),
    /// Its own files didn't open and it had no backup: it started again, empty, and the folder
    /// they were in is kept there.
    StartedAfresh(String),
    /// Its backup couldn't be brought up to date: a copy of the data folder would miss what
    /// changed since.
    BackupBehind,
}
pub(super) enum Work {
    External(ControlRequest),
    Local(mailcraft_ui_egui::DirectoryRequest),
    Storage(mailcraft_ui_egui::StorageRequest),
    /// The business hub's changes the person approved, and every deal read back.
    Hub(mailcraft_ui_egui::HubRequest),
    /// The indexed documents' records, a batch of the window's writes (fork issue 213).
    Documents(mailcraft_ui_egui::DocumentsRequest),
    /// The person kept (`Some(true)`) or rejected (`Some(false)`) an agent's script draft put to
    /// them, or never answered (`None`: it is open again).
    Settle(i64, Option<bool>),
    /// The person chose to carry on from the store's backup after it was refused.
    CarryOn,
    /// The person dismissed the window's notice of where these folders, set aside for a new
    /// store, are kept: the helper stops saying so at each start.
    AfreshShown(Vec<String>),
    /// Search by meaning's vectors, kept or searched for the network layer
    /// (`super::meanings`): its answer is sent on `reply`, however it goes.
    Meaning {
        method: &'static str,
        params: Value,
        reply: Sender<Result<Value, VectorsError>>,
    },
}
/// The most folders set aside for a new store told of at one start.
const AFRESH_MOST: usize = 64;
mod local;
mod starting;
use starting::Pace;

struct Bridge {
    exe: PathBuf,
    cluster: PathBuf,
    #[cfg(unix)]
    mailbox_changed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<Channel>>>,
    client: Option<Client>,
    /// The store's failure to open was already told; each later request retries quietly.
    told_unavailable: bool,
    /// What was told gave the reason its helper named: one named only later is told then.
    told_why: bool,
    /// That its backup is behind was already told, while it still is.
    told_behind: bool,
    /// How long a slow start is waited for before it's said, and how soon a failed one is tried
    /// again.
    pace: Pace,
    /// When a start that failed for no reason its helper named is tried again by itself, and the
    /// wait that led there.
    retry: Option<(Instant, Duration)>,
    /// The backup the window was offered, while the store isn't open.
    offered: Option<starting::Offered>,
    notices: SyncSender<Notice>,
    ctx: egui::Context,
}

impl Bridge {
    /// When the backup beside the store, that it can carry on from, was made.
    fn backup_made(&self) -> Option<i64> {
        #[cfg(unix)]
        let made = mailcraft_agent_store::backup::current::made(&self.cluster);
        // The Windows helper keeps none yet.
        #[cfg(windows)]
        let made = None;
        made
    }

    fn call(&mut self, method: &str, params: &Value, cancelled: impl Fn() -> bool) -> Result<Value, String> {
        self.connect("local.ready", &cancelled)?;
        self.ask(method, params, cancelled)
    }

    /// Start the store when it isn't running: as it is (`local.ready`), or carried on from its
    /// backup (`local.carryOn`).
    fn connect(&mut self, first: &str, cancelled: &impl Fn() -> bool) -> Result<(), String> {
        if self.client.is_none() {
            #[cfg(all(unix, test))]
            let connection = {
                let mut command = std::process::Command::new(&self.exe);
                command
                    .args(["--exact", "desktop::agents::store::tests::private_database_helper", "--ignored"])
                    .env("MAILCRAFT_TEST_STORE_DIR", &self.cluster);
                Client::spawn(command)
            };
            #[cfg(not(all(unix, test)))]
            let connection = Client::open(&self.exe, &self.cluster, Some(&self.stop));
            let mut conn = connection.map_err(|_| STORE_UNAVAILABLE)?;
            #[cfg(unix)]
            {
                let send = self.notices.clone();
                let ctx = self.ctx.clone();
                let changed = self.mailbox_changed.clone();
                conn.listen(move |notified| {
                    use mailcraft_agent_store::unix_worker::Notified;
                    let sent = match notified {
                        Notified::Event(id) => send.send(Notice::Event(id)).is_ok(),
                        // A waiting read of a conversation or a channel looks again.
                        Notified::Message(id) => {
                            changed.store(true, Ordering::Release);
                            send.try_send(Notice::Message(id)).is_ok()
                        }
                        Notified::Channel { channel, message } => {
                            changed.store(true, Ordering::Release);
                            send.try_send(Notice::Channel { channel, message }).is_ok()
                        }
                    };
                    if sent {
                        ctx.request_repaint()
                    }
                })
                .map_err(|_| STORE_UNAVAILABLE)?;
            }
            let mut guard = self.socket.lock().map_err(|_| "Agent storage stopped")?;
            *guard = Some(conn.shutdown_handle().map_err(|_| "Agent storage stopped")?);
            drop(guard);
            if self.stop.load(Ordering::Acquire) || cancelled() {
                return Err("Agent request cancelled".into());
            }
            // Complete startup separately so a cancellation during initdb cannot execute a queued edit.
            // Its answer is waited for however long it takes (`starting`): only its helper's own
            // word, never the wait, says the store can't be used.
            #[cfg(unix)]
            let (ready, slow) = {
                let (notices, ctx, stop) = (&self.notices, &self.ctx, &self.stop);
                let mut said = false;
                let ready = conn.start(first, self.pace.said_after, || {
                    if !std::mem::replace(&mut said, true) {
                        let _ = notices.try_send(Notice::Starting);
                        ctx.request_repaint();
                    }
                    !stop.load(Ordering::Acquire)
                });
                (ready, said)
            };
            #[cfg(windows)]
            let (ready, slow) = (conn.call(first, &Value::Null), false);
            let ready = ready.map_err(|error| {
                self.start_failed(first, &error);
                STORE_UNAVAILABLE
            })?;
            // Each folder set aside for a new store whose notice the window hasn't shown yet.
            let afresh = ready["value"]["afresh"].as_array().map(Vec::as_slice).unwrap_or_default();
            for aside in afresh.iter().filter_map(Value::as_str).take(AFRESH_MOST) {
                let _ = self.notices.try_send(Notice::StartedAfresh(aside.to_owned()));
                self.ctx.request_repaint();
            }
            if ready["value"]["fromBackup"] == true {
                // When the backup was made, as the helper read it before keeping a new one.
                let _ = self.notices.try_send(Notice::CarriedOn(ready["value"]["made"].as_i64(), ready["value"]["setAside"] == true));
                self.ctx.request_repaint();
            }
            // The window may still offer its backup, or have said it's off or slow to start: it
            // hears that it opened. Carried on from its backup, it was just told so.
            let troubled = (self.told_unavailable || slow) && ready["value"]["fromBackup"] != true;
            let _ = self.notices.try_send(Notice::Opened(troubled));
            self.ctx.request_repaint();
            self.told_unavailable = false;
            self.told_why = false;
            self.retry = None;
            self.offered = None;
            self.client = Some(conn);
        }
        Ok(())
    }

    /// The connection to the helper failed: a new one is opened for the next request, and the
    /// window is told.
    fn lost(&mut self) {
        self.client.take();
        let _ = self.notices.try_send(Notice::Unavailable(None, None));
        self.ctx.request_repaint();
    }

    /// Send a scratch-table statement, answered when the helper has run it: meanwhile, this
    /// worker goes on with the other requests (a statement may take its time limit and more).
    #[cfg(unix)]
    fn statement(&mut self, req: ControlRequest) {
        if let Err(error) = self.connect("local.ready", &|| req.ticket.is_cancelled()) {
            reply(&req, Err(error));
            return;
        }
        if self.stop.load(Ordering::Acquire) || req.ticket.is_cancelled() {
            reply(&req, Err("Agent request cancelled".into()));
            return;
        }
        let Some(client) = self.client.as_mut() else {
            reply(&req, Err("Agent storage unavailable".into()));
            return;
        };
        let (method, params) = (req.method.clone(), req.params.clone());
        let sent = client.call_later(&method, &params, Box::new(move |answer| reply(&req, statement_answer(answer))));
        if sent.is_err() {
            self.lost();
        }
    }

    /// Search by meaning's request, answered on `reply`. On Linux and macOS the helper answers
    /// it on a thread of its own, so this worker goes on with the other requests meanwhile (an
    /// exact search reads every vector of an account); on Windows it is answered here, in turn.
    fn meaning(&mut self, method: &str, params: &Value, reply: Sender<Result<Value, VectorsError>>) {
        if let Err(why) = self.connect("local.ready", &|| false) {
            let _ = reply.send(Err(VectorsError::Unavailable(why)));
            return;
        }
        #[cfg(unix)]
        {
            if self.stop.load(Ordering::Acquire) {
                let _ = reply.send(Err(VectorsError::Unavailable("agent store stopped".into())));
                return;
            }
            let Some(client) = self.client.as_mut() else {
                let _ = reply.send(Err(VectorsError::Unavailable("Agent storage unavailable".into())));
                return;
            };
            // A failed send tells `reply` itself.
            if client.call_later(method, params, Box::new(move |answer| drop(reply.send(meaning_answer(answer))))).is_err() {
                self.lost();
            }
        }
        #[cfg(windows)]
        {
            // The Windows helper's refusals come without their reason: a full disk among them.
            let answer = self
                .ask(method, params, || false)
                .map_err(|why| if why == STORE_REFUSED { VectorsError::Store(why) } else { VectorsError::Unavailable(why) });
            let _ = reply.send(answer);
        }
    }

    fn ask(&mut self, method: &str, params: &Value, cancelled: impl Fn() -> bool) -> Result<Value, String> {
        if self.stop.load(Ordering::Acquire) {
            return Err("agent store stopped".into());
        }
        if cancelled() {
            return Err("Agent request cancelled".into());
        }
        let res = self.client.as_mut().ok_or("Agent storage unavailable")?.call(method, params);
        if self.stop.load(Ordering::Acquire) && res.is_err() {
            return Err("agent store stopped".into());
        }
        match res {
            Ok(mut data) => {
                let behind = data["backupBehind"] == true;
                if behind && !std::mem::replace(&mut self.told_behind, true) {
                    let _ = self.notices.try_send(Notice::BackupBehind);
                    self.ctx.request_repaint();
                } else if !behind {
                    self.told_behind = false;
                }
                if let Some(rows) = data["notifications"].as_array() {
                    for row in rows {
                        let Some(id) = row[1].as_i64() else {
                            continue;
                        };
                        let notice = match (row[0].as_str(), row[2].as_i64()) {
                            (Some("event"), _) => Notice::Event(id),
                            (Some("message"), _) => Notice::Message(id),
                            (Some("channel"), Some(channel)) => Notice::Channel { channel, message: id },
                            _ => continue,
                        };
                        let _ = self.notices.try_send(notice);
                    }
                    if !rows.is_empty() {
                        self.ctx.request_repaint();
                    }
                }
                Ok(data["value"].take())
            }
            // A scratch table statement refused, with the limit or rule it met: the agent's to read.
            #[cfg(unix)]
            Err(err) if refused(&err).is_some() => Err(refused(&err).unwrap_or_default()),
            #[cfg(unix)]
            Err(err) if err.kind() == io::ErrorKind::StorageFull => Err(mailcraft_agent_store::scratch::QUOTA_EXCEEDED.into()),
            Err(err) if matches!(err.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput) => Err(STORE_REFUSED.into()),
            Err(_) => {
                // A failed write might already have committed. Open a new connection on the next request.
                self.lost();
                Err("Lost the connection to agent storage".into())
            }
        }
    }

    fn run(&mut self, waiting: Receiver<Work>) {
        let mut pending: Vec<(ControlRequest, Instant)> = Vec::new();
        #[cfg(unix)]
        let _ = self.call("local.ready", &Value::Null, || false);
        loop {
            if self.stop.load(Ordering::Acquire) {
                break;
            }
            let work = if pending.is_empty() {
                match self.idle_for() {
                    None => waiting.recv().ok(),
                    Some(wait) => match waiting.recv_timeout(wait) {
                        Ok(work) => Some(work),
                        Err(RecvTimeoutError::Disconnected) => None,
                        Err(RecvTimeoutError::Timeout) => {
                            self.look_at_offer();
                            self.retry_start();
                            continue;
                        }
                    },
                }
            } else {
                match waiting.recv_timeout(Duration::from_millis(50)) {
                    Ok(work) => Some(work),
                    Err(RecvTimeoutError::Disconnected) => None,
                    Err(RecvTimeoutError::Timeout) => {
                        self.poll(&mut pending);
                        continue;
                    }
                }
            };
            match work {
                Some(Work::External(req)) if !req.ticket.is_cancelled() => {
                    // The private window methods can open files selected in the app. External requests cannot invoke them.
                    if !req.method.starts_with("agents.") {
                        reply(&req, Err("Unknown external storage method".into()));
                        continue;
                    }
                    #[cfg(unix)]
                    if mailcraft_agent_store::desktop_queries::tables::STATEMENTS.contains(&req.method.as_str()) {
                        self.statement(req);
                        continue;
                    }
                    let wait = if matches!(req.method.as_str(), "agents.messages" | "agents.channelRead") { req.params.get("waitMs") } else { None };
                    let until = match wait {
                        Some(v) => match v.as_u64().filter(|n| *n <= 3000) {
                            Some(n) => Instant::now() + Duration::from_millis(n),
                            None => {
                                reply(&req, Err("waitMs must be between 0 and 3000".into()));
                                continue;
                            }
                        },
                        None => Instant::now(),
                    };
                    let result = self.call(&req.method, &req.params, || req.ticket.is_cancelled());
                    if empty(&result) && until > Instant::now() {
                        if pending.len() < 16 {
                            pending.push((req, until));
                        } else {
                            reply(&req, Err("too many waiting mailbox reads".into()));
                        }
                    } else {
                        reply(&req, result);
                    }
                }
                Some(Work::External(_)) => {}
                Some(Work::Local(req)) => local::directory(self, req),
                Some(Work::Storage(req)) => local::storage(self, req),
                Some(Work::Hub(req)) => local::hub(self, req),
                Some(Work::Documents(req)) => local::documents(self, req),
                Some(Work::Settle(draft, kept)) => local::settle(self, draft, kept),
                // The helper that refused the store has ended; a new one carries on. A store
                // that opened since (a failure that passed) is never set aside for its backup.
                Some(Work::CarryOn) if self.client.is_none() => {
                    let _ = self.connect("local.carryOn", &|| false);
                }
                Some(Work::CarryOn) => {}
                // Told only to the helper that said so; one started since says it again.
                #[cfg(unix)]
                Some(Work::AfreshShown(folders)) if self.client.is_some() => {
                    let shown = serde_json::json!({ "folders": folders });
                    let _ = self.ask(mailcraft_agent_store::unix_worker::SHOWN, &shown, || false);
                }
                Some(Work::AfreshShown(_)) => {}
                Some(Work::Meaning { method, params, reply }) => self.meaning(method, &params, reply),
                None => break,
            }
            self.poll(&mut pending);
        }
        for (req, _) in pending {
            reply(&req, Err("agent store stopped".into()));
        }
    }

    fn poll(&mut self, pending: &mut Vec<(ControlRequest, Instant)>) {
        #[cfg(unix)]
        let changed = self.mailbox_changed.swap(false, Ordering::AcqRel);
        pending.retain(|(req, until)| {
            if req.ticket.is_cancelled() {
                return false;
            }
            #[cfg(unix)]
            if !changed && Instant::now() < *until {
                return true;
            }
            let result = self.call(&req.method, &req.params, || req.ticket.is_cancelled());
            if *until > Instant::now() && empty(&result) {
                return true;
            }
            reply(req, result);
            false
        });
    }
}
/// The reason the store gave for refusing a request, if it gave one.
#[cfg(unix)]
fn refused(error: &io::Error) -> Option<String> {
    error.get_ref()?.downcast_ref::<mailcraft_agent_store::unix_worker::Refused>().map(|refused| refused.0.clone())
}

/// A statement's answer as the agent reads it: its rows, or the limit or rule that refused it.
#[cfg(unix)]
fn statement_answer(answer: io::Result<Value>) -> Result<Value, String> {
    match answer {
        Ok(mut data) => Ok(data["value"].take()),
        Err(err) if refused(&err).is_some() => Err(refused(&err).unwrap_or_default()),
        Err(err) if matches!(err.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput) => {
            Err("The storage request failed. Check the credential, arguments and quota.".into())
        }
        Err(_) => Err("Lost the connection to agent storage".into()),
    }
}

/// Search by meaning's answer as the network layer reads it: a full store, one that can't answer
/// now or was lost, and a refusal told apart.
#[cfg(unix)]
fn meaning_answer(answer: io::Result<Value>) -> Result<Value, VectorsError> {
    match answer {
        Ok(mut data) => Ok(data["value"].take()),
        Err(err) => Err(match refused(&err) {
            Some(why) => VectorsError::Store(why),
            None => match err.kind() {
                io::ErrorKind::StorageFull => VectorsError::Full,
                io::ErrorKind::ResourceBusy => VectorsError::Unavailable("the agents' store is busy".into()),
                io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput => VectorsError::Store(STORE_REFUSED.into()),
                _ => VectorsError::Unavailable("Lost the connection to agent storage".into()),
            },
        }),
    }
}

fn empty(r: &Result<Value, String>) -> bool {
    r.as_ref().ok().and_then(|v| v["messages"].as_array()).is_some_and(Vec::is_empty)
}

#[cfg(windows)]
pub(super) fn installed_helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.parent()?.join("agent-store").join("mailcraft-windows-store.exe");
    exe.is_file().then_some(exe)
}

pub(crate) struct Events {
    requests: Option<SyncSender<Work>>,
    /// The queue as search by meaning's vectors reach it ([`Events::meanings`]), emptied as these
    /// events stop.
    meanings: Arc<Mutex<Option<SyncSender<Work>>>>,
    notices: Option<Receiver<Notice>>,
    worker: Option<JoinHandle<()>>,
    stopping: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<Channel>>>,
}
impl Events {
    pub(crate) fn start(root: &Path, ctx: egui::Context) -> Option<Self> {
        Self::start_paced(root, ctx, Pace::default())
    }

    /// [`Events::start`], waiting and trying again as `pace` says.
    fn start_paced(root: &Path, ctx: egui::Context, pace: Pace) -> Option<Self> {
        #[cfg(windows)]
        let exe = installed_helper()?;
        #[cfg(unix)]
        let exe = std::env::current_exe().ok()?;
        let (requests, waiting) = sync_channel(16);
        let (send, notices) = sync_channel(64);
        let stopping = Arc::new(AtomicBool::new(false));
        let socket = Arc::new(Mutex::new(None));
        let mut bridge = Bridge {
            exe,
            cluster: std::path::absolute(root).ok()?.join("agent-store"),
            #[cfg(unix)]
            mailbox_changed: Arc::new(AtomicBool::new(false)),
            stop: stopping.clone(),
            socket: socket.clone(),
            client: None,
            told_unavailable: false,
            told_why: false,
            told_behind: false,
            pace,
            retry: None,
            offered: None,
            notices: send,
            ctx,
        };
        let worker = Builder::new().name("agent-store".into()).spawn(move || bridge.run(waiting)).ok()?;
        let meanings = Arc::new(Mutex::new(Some(requests.clone())));
        Some(Self { requests: Some(requests), meanings, notices: Some(notices), worker: Some(worker), stopping, socket })
    }

    /// Search by meaning's vectors kept in this store, for the pool (`Pool::set_meanings`): each
    /// call goes through this worker, and is told the store has stopped once these events have.
    pub(crate) fn meanings(&self) -> super::meanings::AgentMeanings {
        super::meanings::AgentMeanings::new(self.meanings.clone())
    }
    pub(crate) fn request(&self, req: ControlRequest) {
        if let Some(queue) = &self.requests {
            if let Err(err) = queue.try_send(Work::External(req)) {
                let work = match err {
                    std::sync::mpsc::TrySendError::Full(w) | std::sync::mpsc::TrySendError::Disconnected(w) => w,
                };
                if let Work::External(req) = work {
                    reply(&req, Err("Agent storage unavailable or busy".into()));
                }
            }
        } else {
            reply(&req, Err("Agent storage stopped".into()));
        }
    }
    pub(crate) fn follow(&self, app: &mut mailcraft_ui_egui::MailApp) {
        if let Some(queue) = &self.requests {
            // A full queue takes the window's own requests at a later frame.
            if let Some(req) = app.take_local_directory_request()
                && let Err(TrySendError::Full(Work::Local(req))) = queue.try_send(Work::Local(req))
            {
                app.local_directory_request_later(req);
            }
            if let Some(req) = app.take_local_storage_request()
                && let Err(TrySendError::Full(Work::Storage(req))) = queue.try_send(Work::Storage(req))
            {
                app.local_storage_request_later(req);
            }
            if let Some(req) = app.take_hub_request()
                && let Err(std::sync::mpsc::TrySendError::Full(Work::Hub(req)) | std::sync::mpsc::TrySendError::Disconnected(Work::Hub(req))) =
                    queue.try_send(Work::Hub(req))
            {
                // Sent again a little later, with what's approved meanwhile.
                let _ = req.reply.send(Err(mailcraft_engine::hub::NotKept::Unavailable("Agent storage unavailable or busy".into())));
            }
            if let Some(req) = app.take_documents_request()
                && let Err(TrySendError::Full(Work::Documents(req)) | TrySendError::Disconnected(Work::Documents(req))) =
                    queue.try_send(Work::Documents(req))
            {
                // Sent again a little later, as it was.
                let _ = req.reply.send(Err(mailcraft_engine::DocsNotKept::Unavailable("Agent storage unavailable or busy".into())));
            }
            if app.take_agent_store_carry_on() && queue.try_send(Work::CarryOn).is_err() {
                app.agent_store_unavailable(None, None);
            }
            for (draft, kept) in app.take_agent_script_settles() {
                // A full queue takes it at a later frame.
                if queue.try_send(Work::Settle(draft, kept)).is_err() {
                    app.agent_script_settle_later(draft, kept);
                }
            }
        }
        for row in self.notices.iter().flat_map(Receiver::try_iter).take(64) {
            match row {
                Notice::Event(id) => app.agent_store_event(id),
                Notice::Message(id) => app.agent_mailbox_message(id),
                Notice::Channel { channel, message } => app.agent_channel_message(channel, message),
                Notice::Unavailable(refusal, backup) => app.agent_store_unavailable(refusal, backup),
                Notice::Starting => app.agent_store_starting(),
                Notice::Opened(troubled) => app.agent_store_opened(troubled),
                Notice::BackupNow(made) => app.agent_store_backup_now(made),
                Notice::CarriedOn(made, set_aside) => app.agent_store_carried_on(made, set_aside),
                // Waits in the window until the person dismisses it: this runs hidden too.
                Notice::StartedAfresh(aside) => app.agent_store_started_afresh(&aside),
                Notice::BackupBehind => app.agent_store_backup_behind(),
            }
        }
        // Only what the person dismissed. A full queue takes it at a later frame; a stopped one
        // never, and the helper says it again at its next start.
        let dismissed = app.take_agent_store_afresh_dismissed();
        if !dismissed.is_empty()
            && let Some(queue) = &self.requests
            && let Err(TrySendError::Full(Work::AfreshShown(dismissed))) = queue.try_send(Work::AfreshShown(dismissed))
        {
            app.agent_store_afresh_dismissed_later(dismissed);
        }
    }
}
impl Events {
    /// These events stopped, as dropping them stops them, but the store's worker (and with it
    /// the helper's PostgreSQL, as it shuts down) waited for `wait` at most: whether it ended
    /// within it. Work in the background lets the data folder go within the window's wait: a
    /// helper slow to end is left to end by itself (its connection is closed, and closes with
    /// the process), rather than the window stopping waiting first.
    pub(crate) fn stop_within(mut self, wait: Duration) -> bool {
        self.stop_asking();
        self.worker.take().is_none_or(|worker| join_within(worker, wait))
    }

    /// Nothing more asked of the store, and its worker told to end.
    fn stop_asking(&mut self) {
        self.notices.take();
        self.stopping.store(true, Ordering::Release);
        if let Ok(guard) = self.socket.lock()
            && let Some(socket) = guard.as_ref()
        {
            let _ = socket.shutdown(Shutdown::Both);
        }
        self.requests.take();
        // Guard: the pool holds search by meaning's handle on the queue past these events (the
        // window drops them as it quits, before the pool). The worker waits for work until
        // every sender is gone, so the one that handle reaches goes here; otherwise its join
        // would never return.
        self.meanings.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        self.stop_asking();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// `worker` waited for, `wait` at most: whether it ended within it. One that didn't goes on, by
/// itself.
pub(crate) fn join_within(worker: JoinHandle<()>, wait: Duration) -> bool {
    if worker.is_finished() {
        let _ = worker.join();
        return true;
    }
    let (ended, ending) = sync_channel(1);
    let joining = Builder::new().name("agent-store-end".into()).spawn(move || {
        let _ = worker.join();
        let _ = ended.send(());
    });
    match joining {
        Ok(_) => ending.recv_timeout(wait).is_ok(),
        Err(e) => {
            log::warn!("agents' store: its end can't be waited for ({e})");
            false
        }
    }
}

#[cfg(all(test, unix))]
mod tests;

#[cfg(all(test, unix))]
mod deals_story;

#[cfg(all(test, unix))]
mod documents_story;

#[cfg(all(test, unix))]
mod afresh_tests;

#[cfg(all(test, unix))]
mod start_tests;
