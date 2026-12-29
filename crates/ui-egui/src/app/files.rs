//! Files in and out of the window: from the desktop, pasted or dropped; rules and categories to
//! a file and back; a backup of what the browser keeps, and dated backups of the data folder.

mod backup;
pub(super) mod dropped;
mod feeds;
pub(crate) mod folder_backups;
mod lists;
pub(crate) mod moved_in;

mod plugins;
