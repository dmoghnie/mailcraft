//! Waiting in the tests for what has no time limit of its own: a thread scheduled, threads that
//! hold the data files ending. The deadline only ends a test that would otherwise hang; it is
//! never a measure, and a wait that passes returns as soon as what it waits for is so. Ten seconds
//! ran out with four test runs at once on one computer (load average up to 48).

use std::time::Duration;

/// How long a test waits before it fails, as `mailcraft-net`'s tests wait (`fakes/waiting.rs`).
pub(crate) const DEADLINE: Duration = Duration::from_secs(120);
