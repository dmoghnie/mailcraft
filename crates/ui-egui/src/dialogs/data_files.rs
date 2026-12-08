//! Dialogs: data files, on this computer and in the browser: old mail archived to one, one
//! imported, and the browser's backup.

use super::*;

pub(super) mod archiving;
pub(super) mod backup;
pub(super) mod importing;
pub(super) mod moved_in;
pub use archiving::{ArchiveForm, AutoArchiveForm, FolderArchiveForm, FolderMode};
pub use backup::RestoreForm;
pub(crate) use importing::skip_line;
