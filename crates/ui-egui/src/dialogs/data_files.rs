//! Dialogs: data files, on this computer and in the browser: old mail archived to one, one
//! imported, the browser's backup, and the password the data folder's backups are locked with.

use super::*;

pub(super) mod archiving;
pub(super) mod backup;
pub(super) mod importing;
pub(super) mod locked_backups;
pub(super) mod moved_in;
pub use archiving::{ArchiveForm, AutoArchiveForm, FolderArchiveForm, FolderMode};
pub use backup::RestoreForm;
pub(crate) use importing::skip_line;
pub use locked_backups::{LockForm, RestoreLockedForm};
