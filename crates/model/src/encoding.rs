//! Bytes, names and paths as plain text: base64 (RFC 4648), IMAP's modified UTF-7, and a file's
//! name at the end of a path; and what MailCraft says in its own words, as a template and the
//! values that fill it.

pub mod base64;
pub mod path;
pub mod phrase;
pub mod utf7;
