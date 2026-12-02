//! Mail arriving in an Inbox sorted by MailCraft's AI as it comes: whether it needs the person
//! (`needs_me`), and what it suggests doing with it (`suggestions`); and the mail already here
//! looked through for spam that got past the server (`spam_check`).

mod needs_me;
mod spam_check;
mod suggestions;

pub(crate) use needs_me::{NeedsMe, commands as needs_me_commands};
pub use spam_check::{SPAM_FOUND_MOST, SpamCheck, SpamCheckState, SpamFound};
pub(crate) use spam_check::{SpamChecking, commands as spam_check_commands};
pub use suggestions::TriageSuggestion;
pub(crate) use suggestions::{Triage, commands as triage_commands};
