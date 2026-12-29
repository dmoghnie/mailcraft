//! UI tests: MailCraft's AI in the window: its assistant, and the agents let in.

use super::*;

mod agent_proposals;
mod agent_record;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod agent_scripts;
mod agent_store;
pub(super) mod agents;
mod ai_models;
mod allowed;
mod assistant;
mod browser_readiness;
mod deals;
mod loops;
mod memory;
mod moved_in;
mod secrets;
