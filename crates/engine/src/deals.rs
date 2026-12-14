//! The business hub's deals as the session works on them: made, changed and closed by hand
//! (`hub.save`), and their conversations followed to where their messages are. What a deal is,
//! and how a change to one is checked and kept, is the hub's (`crate::hub`); this is the part
//! that needs the session (its undo, its contacts, tasks and folders).

mod editing;
mod following;
