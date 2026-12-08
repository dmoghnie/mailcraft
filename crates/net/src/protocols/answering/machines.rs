//! How the servers are asked: grouped by the machine their names lead to (names that share an
//! address are one machine), each machine by [`PER_SERVER`] askers taking its servers best first,
//! never two at once on one port, each given [`PROBE_TRY`] a step. A port nothing answered on
//! (in that time) isn't tried again under another name for the same address, and a server worse
//! than one of its kind that answered isn't asked.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use mailcraft_model::ServerConfig;

use super::{Answer, Kind, PER_SERVER, PROBE_TRY, Said, answers};

/// What every asker shares: per list, the best place that answered so far, and whether the
/// probe is over (nothing more is asked).
pub(super) struct Shared {
    imap: AtomicUsize,
    smtp: AtomicUsize,
    pub(super) over: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Shared { imap: AtomicUsize::new(usize::MAX), smtp: AtomicUsize::new(usize::MAX), over: AtomicBool::new(false) }
    }
}

impl Shared {
    fn best(&self, kind: Kind) -> &AtomicUsize {
        match kind {
            Kind::Imap => &self.imap,
            Kind::Smtp => &self.smtp,
        }
    }
}

/// One server to ask: its list, its place there, the order it's asked in, and where it is.
struct Job {
    kind: Kind,
    i: usize,
    order: usize,
    server: ServerConfig,
    at: Vec<IpAddr>,
}

/// One machine's servers still to ask, the ports being asked now, and the addresses and port
/// of each that nothing answered on.
#[derive(Default)]
struct Machine {
    jobs: VecDeque<Job>,
    busy: Vec<u16>,
    dead: Vec<(Vec<IpAddr>, u16)>,
}

impl Machine {
    /// The next server worth asking on a port not being asked now, marked as being asked.
    /// Dropped on the way: one worse than an answer of its list, and (told as not answering)
    /// one whose every address was tried on its port with nothing answering.
    fn next(&mut self, shared: &Shared, said: &Said) -> Option<Job> {
        let dead = &self.dead;
        self.jobs.retain(|j| {
            let gone = dead.iter().any(|(at, port)| *port == j.server.port && j.at.iter().all(|a| at.contains(a)));
            if gone {
                let _ = said.send((j.kind, j.i, false));
            }
            !gone && shared.best(j.kind).load(Ordering::Relaxed) >= j.i
        });
        let free = self.jobs.iter().position(|j| !self.busy.contains(&j.server.port))?;
        let job = self.jobs.remove(free)?;
        self.busy.push(job.server.port);
        Some(job)
    }

    /// `job` asked, `answer` its answer.
    fn done(&mut self, job: &Job, answer: Answer) {
        self.busy.retain(|p| *p != job.server.port);
        if answer == Answer::Unreachable {
            self.dead.push((job.at.clone(), job.server.port));
        }
    }
}

/// Start asking `imap` and `smtp` (best first): each answer goes to `said`. A server whose name
/// doesn't resolve by `until` is told as not answering.
pub(super) fn ask(imap: &[ServerConfig], smtp: &[ServerConfig], until: Instant, shared: &Arc<Shared>, pinned: &[String], said: &Said) {
    let pinned: Arc<[String]> = pinned.into();
    let mut jobs = in_turn(imap, smtp);
    let at = addresses(&jobs, until);
    for j in &mut jobs {
        j.at = at.get(&j.server.host).cloned().unwrap_or_default();
    }
    for machine in by_machine(jobs, said) {
        start(machine, until, shared, &pinned, said);
    }
}

/// Every server to ask, in the order asked: each list's best first, IMAP's and SMTP's in turn,
/// so a machine's first two connections are for its best IMAP server and its best SMTP one.
fn in_turn(imap: &[ServerConfig], smtp: &[ServerConfig]) -> Vec<Job> {
    let mut jobs: Vec<Job> = [(Kind::Imap, imap), (Kind::Smtp, smtp)]
        .into_iter()
        .flat_map(|(kind, list)| list.iter().enumerate().map(move |(i, s)| Job { kind, i, order: 0, server: s.clone(), at: Vec::new() }))
        .collect();
    jobs.sort_by_key(|j| (j.i, j.kind == Kind::Smtp));
    jobs.into_iter().enumerate().map(|(order, j)| Job { order, ..j }).collect()
}

/// The addresses each host named in `jobs` leads to, looked up at once, as far as they're known
/// by `until`; none for a name that doesn't resolve.
fn addresses(jobs: &[Job], until: Instant) -> HashMap<String, Vec<IpAddr>> {
    let mut hosts: Vec<String> = jobs.iter().map(|j| j.server.host.clone()).collect();
    hosts.sort();
    hosts.dedup();
    let (tx, rx) = mpsc::channel::<(String, Vec<IpAddr>)>();
    let mut asked = 0usize;
    for host in hosts {
        let told = tx.clone();
        let spawned = std::thread::Builder::new().name("mail-probe".into()).spawn(move || {
            let found = (host.as_str(), 0).to_socket_addrs().map(|a| a.take(64).map(|a| a.ip()).collect()).unwrap_or_default();
            let _ = told.send((host, found));
        });
        match spawned {
            Ok(_) => asked += 1,
            Err(e) => log::warn!("autoconfiguration: {e}"),
        }
    }
    drop(tx);
    let mut at = HashMap::new();
    while at.len() < asked {
        let Ok((host, found)) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) else { break };
        at.insert(host, found);
    }
    at
}

/// `jobs` grouped by the machine each leads to (names sharing an address are one machine), each
/// in the order asked. One whose name leads nowhere is told as not answering.
fn by_machine(jobs: Vec<Job>, said: &Said) -> Vec<Machine> {
    let mut machines: Vec<(Vec<IpAddr>, Vec<Job>)> = Vec::new();
    for job in jobs {
        if job.at.is_empty() {
            let _ = said.send((job.kind, job.i, false));
            continue;
        }
        // Every machine this name shares an address with is one with it.
        let (same, apart): (Vec<_>, Vec<_>) =
            std::mem::take(&mut machines).into_iter().partition(|(known, _)| known.iter().any(|a| job.at.contains(a)));
        let mut merged = (job.at.clone(), vec![job]);
        for (known, jobs) in same {
            merged.0.extend(known);
            merged.1.extend(jobs);
        }
        merged.0.sort();
        merged.0.dedup();
        machines = apart;
        machines.push(merged);
    }
    machines
        .into_iter()
        .map(|(_, mut jobs)| {
            jobs.sort_by_key(|j| j.order);
            Machine { jobs: jobs.into(), ..Machine::default() }
        })
        .collect()
}

/// [`PER_SERVER`] askers for one machine, asking until `until`. When none could be started, its
/// servers are told as not answering.
fn start(machine: Machine, until: Instant, shared: &Arc<Shared>, pinned: &Arc<[String]>, said: &Said) {
    let askers = machine.jobs.len().min(PER_SERVER);
    let machine = Arc::new(Mutex::new(machine));
    let mut started = 0usize;
    for _ in 0..askers {
        let (machine, shared, pinned, told) = (Arc::clone(&machine), Arc::clone(shared), Arc::clone(pinned), said.clone());
        match std::thread::Builder::new().name("mail-probe".into()).spawn(move || ask_in_turn(&machine, until, &shared, &pinned, &told)) {
            Ok(_) => started += 1,
            Err(e) => log::warn!("autoconfiguration: {e}"),
        }
    }
    if started == 0 {
        let left: Vec<Job> = machine.lock().map(|mut m| m.jobs.drain(..).collect()).unwrap_or_default();
        for job in left {
            let _ = said.send((job.kind, job.i, false));
        }
    }
}

/// Ask a machine's servers one at a time, until none is left that another asker isn't on, or
/// the probe is over. Each is given [`PROBE_TRY`] for each step (no more than is left until
/// `until`): a port that hangs gives up this asker for the next server well before the probe
/// is over, where the usual time limits ([`crate::stream::IO_TIMEOUT`]) would outlast it.
fn ask_in_turn(machine: &Mutex<Machine>, until: Instant, shared: &Shared, pinned: &[String], said: &Said) {
    while !shared.over.load(Ordering::Relaxed) {
        let within = PROBE_TRY.min(until.saturating_duration_since(Instant::now()));
        if within.is_zero() {
            return;
        }
        let Some(job) = machine.lock().ok().and_then(|mut m| m.next(shared, said)) else { return };
        let answer = answers(job.kind, &job.server, pinned, within);
        if answer == Answer::Yes {
            shared.best(job.kind).fetch_min(job.i, Ordering::Relaxed);
        }
        if let Ok(mut m) = machine.lock() {
            m.done(&job, answer);
        }
        let _ = said.send((job.kind, job.i, answer == Answer::Yes));
    }
}
