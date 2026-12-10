//! The pool's work on data files, each on a thread of its own: read into an account, made
//! smaller, and backed up.

use super::*;

pub(super) mod backups;
pub(super) mod compact;
pub(super) mod imports;
