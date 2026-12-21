//! How AI settings › Record names where a question went and whose mail it held.

use super::*;
use mailcraft_engine::AiLogEntry;

/// Where it went: the profile's name, then the model at its server, leaving out what a record
/// hasn't (a page read in a Chrome tab has no profile or model, only its site).
pub(super) fn went_to(e: &AiLogEntry) -> String {
    let at = if e.model.trim().is_empty() { e.server.clone() } else { tf!("{model} at {server}", model = e.model, server = e.server) };
    [e.profile.as_str(), at.as_str()].into_iter().filter(|part| !part.trim().is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Whose mail it held: each account the record names (their ids, between commas, when a chat held
/// several), by its address, or its name where it has none; an account since removed by its id.
pub(super) fn whose(s: &Session, accounts: &str) -> String {
    let named = |id: &str| {
        s.account(id).map_or_else(|| id.to_string(), |a| if a.config.email.is_empty() { a.config.name.clone() } else { a.config.email.clone() })
    };
    accounts.split(',').map(str::trim).filter(|id| !id.is_empty()).map(named).collect::<Vec<_>>().join(", ")
}
