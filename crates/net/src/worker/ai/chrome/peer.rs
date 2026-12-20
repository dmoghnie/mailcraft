//! Who is on the other end of Chrome's socket: the same user (the folder already keeps others
//! out), running MailCraft's own Chrome host, the executable the kernel says the process runs
//! (`proc_pidpath`, through `libproc`), never what it says of itself.
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// What the system says of a peer: its user, and the executable it runs (none: unknown).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Facts {
    pub(super) uid: Option<u32>,
    pub(super) exe: Option<PathBuf>,
}

pub(super) fn facts(stream: &UnixStream) -> Facts {
    let uid = nix::unistd::getpeereid(stream).ok().map(|(uid, _)| uid.as_raw());
    let pid = nix::sys::socket::getsockopt(stream, nix::sys::socket::sockopt::LocalPeerPid).ok();
    let exe = pid.filter(|p| *p > 0).and_then(|p| libproc::proc_pid::pidpath(p).ok().map(PathBuf::from));
    Facts { uid, exe }
}

/// Whether a peer with `facts` may connect: the user `own_uid`, running one of `hosts` (each
/// compared as the file it is, links followed).
pub(super) fn allowed(facts: &Facts, own_uid: u32, hosts: &[PathBuf]) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let Some(exe) = facts.exe.as_deref().and_then(real) else { return false };
    facts.uid == Some(own_uid) && hosts.iter().filter_map(|h| real(h)).any(|h| h == exe)
}
